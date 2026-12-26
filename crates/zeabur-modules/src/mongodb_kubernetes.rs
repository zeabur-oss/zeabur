//! MongoDB Controllers for Kubernetes (MCK): MongoDB replica sets from `MongoDBCommunity` objects.
//!
//! Zeabur shows them and edits only their YAML. It does not create or delete them, and MCK
//! Community has no backup of its own, so Zeabur cannot back one up or restore it [mck-crd].
//!
//! # As a database
//!
//! The operator runs one StatefulSet named after the object, with one pod per member of
//! `spec.members`, labelled `app: <service>` [mck-sts]. Each member's data is in the claim
//! `data-volume-<name>-<n>`, 10G unless `spec.statefulSet` overrides the claim template
//! [mck-arch]. The Service is `spec.statefulSet.spec.serviceName`, else `<name>-svc`, and the
//! replica set is named after the object; `mongod` listens on `net.port` of
//! `spec.additionalMongodConfig`, else 27017. With `spec.security.tls.enabled`, connections use
//! TLS [mck-types].
//!
//! `status.phase` is `Running` once every member has reached its goal, `Pending` while the
//! operator works towards it and `Failed` when it cannot [mck-controller].
//!
//! # Users
//!
//! There is no administrator account to sign in as: the people who run the database list its
//! users in `spec.users`. For each, the operator writes a Secret with the keys `username` and
//! `password`, named `users[].connectionStringSecretName`, else `<name>-<db>-<user>` made into a
//! DNS subdomain name; `db` defaults to `admin` [mck-deploy] [mck-users]. Zeabur connects as the
//! first user.
//!
//! [mck-crd]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/config/crd/bases/mongodbcommunity.mongodb.com_mongodbcommunity.yaml
//! [mck-arch]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/docs/mongodbcommunity/architecture.md
//! [mck-deploy]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/docs/mongodbcommunity/deploy-configure.md
//! [mck-users]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/docs/mongodbcommunity/users.md
//! [mck-types]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/mongodb-community-operator/api/v1/mongodbcommunity_types.go
//! [mck-sts]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/mongodb-community-operator/controllers/construct/mongodbstatefulset.go
//! [mck-controller]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/mongodb-community-operator/controllers/replica_set_controller.go

pub mod crd;

#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;

use self::crd::{MongoDBCommunity, MongoDBCommunitySpec, Phase};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State};
use crate::{Module, NotReadable, Read, filled, try_parsed, wire_name};

/// The module.
pub static MODULE: Module = Module {
    id: "mongodb-kubernetes",
    component: None,
    capability: "mongodb",
    reads: &[CLUSTERS],
    http: &[],
};

/// `mongodbcommunity.mongodb.com/v1` `MongoDBCommunity`, in the project's namespace.
pub const CLUSTERS: Read = Read {
    group: "mongodbcommunity.mongodb.com",
    version: "v1",
    resource: "mongodbcommunity",
    kind: "MongoDBCommunity",
};

/// The claim template holding each member's data.
const DATA_VOLUME: &str = "data-volume";
/// The container `mongod` runs in.
const MONGOD: &str = "mongod";

/// A replica set with no status yet has not been seen by the operator: it is starting.
const fn state(phase: Option<&Phase>, members: i64) -> State {
    match phase {
        Some(Phase::Running) => databases::by_members(members, members),
        None | Some(Phase::Pending) => State::Progressing,
        Some(Phase::Failed) => State::Failed,
        Some(Phase::Other(_)) => State::Unknown,
    }
}

/// `name` as the operator makes it a DNS subdomain name: unchanged when it is one, else in lower
/// case, each run of other characters than letters, digits and `-` made one `-`, without `-` at
/// either end, at most 253 characters (`NormalizeName`, `pkg/util/util.go`, 1.16.0).
fn subdomain(name: &str) -> String {
    let valid = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    if valid {
        return name.to_owned();
    }
    let mut out = String::with_capacity(name.len());
    for c in name.to_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
            c
        } else {
            '-'
        };
        if !(c == '-' && out.ends_with('-')) {
            out.push(c);
        }
    }
    out.trim_matches('-').chars().take(253).collect()
}

/// The first user, and the Secret the operator writes its credentials to.
fn first_user(spec: &MongoDBCommunitySpec, name: &str) -> Option<AppUser> {
    let user = spec.users.first()?;
    let username = filled(Some(&user.name))?;
    let db = filled(user.db.as_ref()).unwrap_or_else(|| "admin".to_owned());
    let secret = filled(user.connection_string_secret_name.as_ref())
        .unwrap_or_else(|| subdomain(&format!("{name}-{db}-{username}")));
    Some(AppUser {
        username,
        database: Some(db),
        secret_name: secret,
        password_key: "password".to_owned(),
    })
}

/// The options of a connection to the replica set `name`.
fn options(spec: &MongoDBCommunitySpec, name: &str) -> String {
    let tls = spec
        .security
        .as_ref()
        .and_then(|s| s.tls)
        .is_some_and(|t| t.enabled);
    let tls = if tls { "&tls=true" } else { "" };
    format!("replicaSet={name}{tls}")
}

/// One `MongoDBCommunity` as an unmanaged database.
///
/// A replica set with no status yet is starting.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
///
/// # Errors
///
/// When the object does not read as its kind: a missing `spec.users`, a status
/// without `phase`, a field of another shape than the CRD gives.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn database(namespace: &str, cluster: &DynamicObject) -> Result<Database, NotReadable> {
    let name = cluster.metadata.name.clone().unwrap_or_default();
    let parsed = try_parsed::<MongoDBCommunity>(cluster)?;
    let spec = &parsed.spec;
    let status = parsed.status.as_ref();
    let members = spec.members;
    let phase = status.map(|s| &s.phase);
    let state = state(phase, members);
    let stateful_set = spec.stateful_set.as_ref().map(|s| &s.spec);
    let service = stateful_set
        .and_then(|s| filled(s.service_name.as_ref()))
        .unwrap_or_else(|| format!("{name}-svc"));
    let config = spec.additional_mongod_config.as_ref();
    let port = config
        .and_then(|c| c.net_port.or_else(|| c.net.and_then(|n| n.port)))
        .unwrap_or(27017);
    let claim = stateful_set
        .into_iter()
        .flat_map(|s| &s.volume_claim_templates)
        .find(|c| c.metadata.as_ref().and_then(|m| m.name.as_deref()) == Some(DATA_VOLUME))
        .and_then(|c| c.spec.as_ref());
    let resources = stateful_set
        .and_then(|s| s.template.as_ref())
        .and_then(|t| t.spec.as_ref())
        .into_iter()
        .flat_map(|s| &s.containers)
        .find(|c| c.name == MONGOD)
        .and_then(|c| c.resources.clone());
    let user = first_user(spec, &name);
    Ok(Database {
        display_name: databases::display_name(&cluster.metadata),
        provenance: zeabur_graph::provenance(&cluster.metadata),
        group: None,
        origin: zeabur_model::ObjectReference::complete(
            "mongodbcommunity.mongodb.com/v1",
            "MongoDBCommunity",
            Some(namespace),
            &name,
        ),
        engine: Engine::Mongodb,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", CLUSTERS.group, CLUSTERS.version),
        api_group: CLUSTERS.group.to_owned(),
        api_group_version: CLUSTERS.version.to_owned(),
        kind: CLUSTERS.kind.to_owned(),
        resource: CLUSTERS.resource.to_owned(),
        state,
        readiness: None,
        conditions: crate::conditions(cluster)?,
        phase: phase.and_then(wire_name),
        message: status.and_then(|s| filled(s.message.as_ref())),
        members,
        ready: if state == State::Ready { members } else { 0 },
        primary: None,
        version: status
            .and_then(|s| filled(s.version.as_ref()))
            .or_else(|| filled(spec.version.as_ref())),
        patch_version: None,
        automatic_updates: None,
        image: None,
        storage: Some(
            claim
                .and_then(|c| c.resources.as_ref())
                .and_then(|r| r.requests.as_ref())
                .and_then(|r| r.get("storage"))
                .map_or_else(|| "10G".to_owned(), |q| q.0.clone()),
        ),
        storage_class: claim.and_then(|c| c.storage_class_name.clone()),
        claims: Vec::new(),
        resources,
        connection: Connection {
            host: format!("{service}.{namespace}.svc"),
            port,
            database: user.as_ref().and_then(|u| u.database.clone()),
            username: user.as_ref().map(|u| u.username.clone()),
            secret_name: user.as_ref().map_or_default(|u| u.secret_name.clone()),
            username_key: Some("username".to_owned()),
            password_key: "password".to_owned(),
            options: Some(options(spec, &name)),
        },
        app: user,
        backups: Backups::default(),
        backup_abilities: None,
        shell: None,
        created_at: cluster.metadata.creation_timestamp.as_ref().map(|t| t.0),
        per_thread_caches: None,
        object: databases::written(cluster),
        pods: Vec::new(),
        restored: None,
        unmanaged: true,
        errors: Vec::new(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn cluster(spec: Value, status: Option<Value>) -> DynamicObject {
        let mut cluster = json!({
            "apiVersion": "mongodbcommunity.mongodb.com/v1", "kind": "MongoDBCommunity",
            "metadata": {"name": "mongo", "namespace": "shop"},
        });
        cluster["spec"] = spec;
        if let Some(status) = status {
            cluster["status"] = status;
        }
        object(cluster)
    }

    fn database(namespace: &str, cluster: &DynamicObject) -> Database {
        super::database(namespace, cluster).unwrap()
    }

    #[test]
    fn a_running_replica_set_with_its_first_user() {
        let db = database(
            "shop",
            &cluster(
                json!({
                    "members": 3, "type": "ReplicaSet", "version": "8.0.4",
                    "security": {"authentication": {"modes": ["SCRAM"]}},
                    "users": [{"name": "my-user", "db": "admin",
                        "passwordSecretRef": {"name": "my-user-password"},
                        "roles": [{"name": "readWrite", "db": "app"}],
                        "scramCredentialsSecretName": "my-scram"}],
                    "statefulSet": {"spec": {"volumeClaimTemplates": [{
                        "metadata": {"name": "data-volume"},
                        "spec": {"storageClassName": "local-path",
                            "resources": {"requests": {"storage": "5Gi"}}}}]}}
                }),
                Some(
                    json!({"phase": "Running", "version": "8.0.4", "mongoUri": "mongodb://x",
                    "currentMongoDBMembers": 3, "currentStatefulSetReplicas": 3}),
                ),
            ),
        );
        assert!(db.unmanaged);
        assert_eq!((db.state, db.members, db.ready), (State::Ready, 3, 3));
        assert_eq!(db.version.as_deref(), Some("8.0.4"));
        assert_eq!(
            (db.storage.as_deref(), db.storage_class.as_deref()),
            (Some("5Gi"), Some("local-path"))
        );
        let c = &db.connection;
        assert_eq!((c.host.as_str(), c.port), ("mongo-svc.shop.svc", 27017));
        assert_eq!(c.secret_name, "mongo-admin-my-user");
        assert_eq!(c.username.as_deref(), Some("my-user"));
        assert_eq!(c.options.as_deref(), Some("replicaSet=mongo"));
        assert_eq!(db.app.as_ref().unwrap().secret_name, "mongo-admin-my-user");
        assert!(db.backups.store.is_none() && db.backups.runs.is_empty());
        let shell = db.terminal();
        assert_eq!(
            (shell.pod.as_str(), shell.container.as_str()),
            ("mongo-0", "mongod")
        );
        assert_eq!(shell.command, ["mongosh", "--port", "27017"]);
    }

    #[test]
    fn the_spec_moves_the_service_port_and_user_secret() {
        let db = database(
            "shop",
            &cluster(
                json!({
                    "members": 1, "type": "ReplicaSet", "version": "7.0.12",
                    "security": {"tls": {"enabled": true}},
                    "additionalMongodConfig": {"net.port": 27018},
                    "users": [{"name": "App_User", "db": "shop",
                        "connectionStringSecretName": "shop-login"}],
                    "statefulSet": {"spec": {"serviceName": "db"}}
                }),
                Some(json!({"phase": "Pending", "message": "ReplicaSet is not yet ready"})),
            ),
        );
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.storage.as_deref(), Some("10G"));
        let c = &db.connection;
        assert_eq!((c.host.as_str(), c.port), ("db.shop.svc", 27018));
        assert_eq!(c.secret_name, "shop-login");
        assert_eq!(c.options.as_deref(), Some("replicaSet=mongo&tls=true"));
        assert_eq!(
            db.terminal().command,
            [
                "bash",
                "-c",
                "exec mongosh --port 27018 --tls --tlsCAFile /var/lib/tls/ca/*.pem \
                 --tlsAllowInvalidHostnames"
            ]
        );
    }

    #[test]
    fn a_user_secret_name_is_made_a_subdomain_name_as_the_operator_does() {
        assert_eq!(subdomain("mongo-admin-my-user"), "mongo-admin-my-user");
        assert_eq!(subdomain("mongo-admin-App_User"), "mongo-admin-app-user");
        assert_eq!(subdomain("mongo-$external-_x_"), "mongo-external-x");
    }

    #[test]
    fn without_users_there_is_no_one_to_connect_as() {
        let db = database(
            "shop",
            &cluster(
                json!({"members": 3, "type": "ReplicaSet", "users": []}),
                Some(json!({"phase": "Failed", "message": "error"})),
            ),
        );
        assert_eq!((db.state, db.ready), (State::Failed, 0));
        assert_eq!(db.connection.secret_name, "");
        assert_eq!(db.app, None);
    }

    #[test]
    fn a_replica_set_without_status_is_progressing_and_a_status_that_does_not_read_is_a_gap() {
        let spec = json!({"members": 1, "users": []});
        let db = database("shop", &cluster(spec.clone(), None));
        assert_eq!((db.state, db.phase), (State::Progressing, None));
        for status in [
            json!("Running"),
            json!({"phase": 3}),
            json!({"version": "8.0.4"}),
        ] {
            let error = super::database("shop", &cluster(spec.clone(), Some(status))).unwrap_err();
            assert_eq!(error.name, "mongo");
        }
    }

    #[test]
    fn a_replica_set_that_does_not_read_is_an_error_for_that_object_alone() {
        for spec in [
            json!({"members": "three", "users": []}),
            json!({"members": 1}),
            Value::Null,
        ] {
            let error = super::database("shop", &cluster(spec, None)).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("MongoDBCommunity", "mongo")
            );
        }
    }

    #[test]
    fn a_replica_set_without_members_has_none() {
        let db = database("shop", &cluster(json!({"users": []}), None));
        assert_eq!(db.members, 0);
    }

    #[test]
    fn a_newer_operator_with_extra_fields_and_a_new_phase_still_reads() {
        let db = database(
            "shop",
            &cluster(
                json!({"members": 1, "users": [], "futureSpec": {"a": 1}}),
                Some(json!({"phase": "Hibernating", "futureStatus": 1})),
            ),
        );
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.phase.as_deref(), Some("Hibernating"));
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let cluster: DynamicObject = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/mongodb-kubernetes-1.16.0/mongodbcommunity.yaml"
        ))
        .unwrap();
        let db = database("shop", &cluster);
        assert_eq!((db.state, db.members), (State::Progressing, 3));
        assert_eq!(db.version.as_deref(), Some("6.0.5"));
        assert_eq!(db.connection.secret_name, "example-mongodb-admin-my-user");
    }

    #[test]
    fn a_phase_gives_no_readiness_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(json!({"phase": "Running"}), conditions.as_ref());
            let spec = json!({"members": 1, "type": "ReplicaSet", "version": "8.0.4",
                "security": {"authentication": {"modes": ["SCRAM"]}}, "users": []});
            let db = database("shop", &cluster(spec, Some(status)));
            assert_eq!(db.readiness, None, "{readiness:?}");
            assert_eq!(db.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }
}
