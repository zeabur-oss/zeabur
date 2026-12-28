//! The Dragonfly Operator: Redis-compatible stores from `Dragonfly` objects [df-api].
//!
//! # As a database
//!
//! A `Dragonfly` runs the StatefulSet of its name, whose pods the operator labels with
//! `app: <name>`, `app.kubernetes.io/name: dragonfly`, and `role: master` or `role: replica`;
//! there is no `app.kubernetes.io/instance`. Clients connect through the Service of its name on
//! port 6379, which sends them to the master. `status.phase` is `Ready`, `Configuring`,
//! `RollingUpdate` or `ResourcesCreated` [df-api]. `spec.authentication.passwordFromSecret` names
//! the password.
//!
//! # No backups
//!
//! Dragonfly writes snapshots to `spec.snapshot.dir` and loads the newest one at start. That
//! folder is where the store persists, not a separate copy, so Zeabur shows no backups for it.
//!
//! [df-api]: https://github.com/dragonflydb/dragonfly-operator/blob/v1.7.1/api/v1alpha1/dragonfly_types.go

pub mod crd;
pub mod writes;

#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;

use self::crd::{Dragonfly, Phase};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State};
use crate::{Module, NotReadable, Read, filled, try_parsed, wire_name};

/// The module.
pub static MODULE: Module = Module {
    id: "dragonfly-operator",
    component: Some("dragonfly-operator"),
    capability: "redis",
    reads: &[STORES],
    http: &[],
};

/// `dragonflydb.io/v1alpha1` `Dragonfly`, in the project's namespace.
pub const STORES: Read = Read {
    group: "dragonflydb.io",
    version: "v1alpha1",
    resource: "dragonflies",
    kind: "Dragonfly",
};

/// A store with no status yet has not been seen by the operator: it is starting.
const fn state(phase: Option<&Phase>, members: i64) -> State {
    match phase {
        Some(Phase::Ready) => databases::by_members(members, members),
        None | Some(Phase::Configuring | Phase::RollingUpdate | Phase::ResourcesCreated) => {
            State::Progressing
        }
        Some(Phase::NotReady) => State::Degraded,
        Some(Phase::Other(_)) => State::Unknown,
    }
}

/// One `Dragonfly` as a database.
///
/// A store with no status yet is starting.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
///
/// # Errors
///
/// When the object does not read as its kind: a missing `spec`, a field of
/// another shape than the CRD gives.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn database(namespace: &str, store: &DynamicObject) -> Result<Database, NotReadable> {
    let name = store.metadata.name.clone().unwrap_or_default();
    let parsed = try_parsed::<Dragonfly>(store)?;
    let spec = &parsed.spec;
    let members = spec.replicas;
    let phase = parsed.status.as_ref().and_then(|s| s.phase.as_ref());
    let state = state(phase, members);
    let image = filled(spec.image.as_ref());
    let claim = spec
        .snapshot
        .as_ref()
        .and_then(|s| s.persistent_volume_claim_spec.as_ref());
    let secret = spec
        .authentication
        .as_ref()
        .and_then(|a| a.password_from_secret.as_ref())
        .filter(|s| !s.name.is_empty());
    let password = (
        secret.map(|s| s.name.clone()),
        secret.map_or_else(|| "password".to_owned(), |s| s.key.clone()),
    );
    let storage = claim
        .and_then(|c| c.resources.as_ref())
        .and_then(|r| r.requests.as_ref())
        .and_then(|r| r.get("storage"))
        .and_then(databases::quantity);
    let storage_class = claim.and_then(|c| filled(c.storage_class_name.as_ref()));
    Ok(Database {
        display_name: databases::display_name(&store.metadata),
        provenance: zeabur_graph::provenance(&store.metadata),
        group: None,
        origin: zeabur_model::ObjectReference::complete(
            "dragonflydb.io/v1alpha1",
            "Dragonfly",
            Some(namespace),
            &name,
        ),
        engine: Engine::Dragonfly,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", STORES.group, STORES.version),
        api_group: STORES.group.to_owned(),
        api_group_version: STORES.version.to_owned(),
        kind: STORES.kind.to_owned(),
        resource: STORES.resource.to_owned(),
        state,
        readiness: None,
        conditions: crate::conditions(store)?,
        phase: phase.and_then(wire_name),
        message: None,
        members,
        ready: if state == State::Ready { members } else { 0 },
        primary: None,
        version: image.as_deref().and_then(version),
        patch_version: None,
        automatic_updates: None,
        image,
        storage,
        storage_class,
        claims: Vec::new(),
        resources: spec.resources.clone(),
        connection: Connection {
            host: format!("{name}.{namespace}.svc"),
            port: 6379,
            database: None,
            username: None,
            secret_name: password.0.clone().unwrap_or_default(),
            username_key: None,
            password_key: password.1.clone(),
            options: None,
        },
        app: password.0.map(|secret| AppUser {
            username: "default".to_owned(),
            database: None,
            secret_name: secret,
            password_key: password.1,
        }),
        backups: Backups::default(),
        backup_abilities: None,
        shell: None,
        created_at: store.metadata.creation_timestamp.as_ref().map(|t| t.0),
        per_thread_caches: None,
        object: databases::written(store),
        pods: Vec::new(),
        restored: databases::restored(&store.metadata, state, crate::backups::Outcome::Unknown),
        unmanaged: false,
        errors: Vec::new(),
        name,
    })
}

fn version(image: &str) -> Option<String> {
    databases::tag(image).map(|tag| tag.trim_start_matches('v').to_owned())
}

/// Show the running image for a store that follows the operator's default.
pub fn running_image(database: &mut Database, image: &str) {
    if database.image.is_none() {
        database.version = version(image);
        database.image = Some(image.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn store(spec: Value, status: Option<Value>) -> DynamicObject {
        let mut store = json!({
            "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache", "namespace": "shop"},
        });
        store["spec"] = spec;
        if let Some(status) = status {
            store["status"] = status;
        }
        object(store)
    }

    fn database(namespace: &str, store: &DynamicObject) -> Database {
        super::database(namespace, store).unwrap()
    }

    #[test]
    fn snapshots_in_a_bucket_are_not_backups() {
        let db = database(
            "shop",
            &store(
                json!({
                    "replicas": 2,
                    "image": "docker.dragonflydb.io/dragonflydb/dragonfly:v1.34.1",
                    "args": ["--s3_endpoint=s3.example.com"],
                    "env": [{"name": "AWS_SECRET_ACCESS_KEY", "valueFrom": {"secretKeyRef": {
                        "name": "cache-backups-s3", "key": "AWS_SECRET_ACCESS_KEY"}}}],
                    "authentication": {"passwordFromSecret": {"name": "cache-auth", "key": "password"}},
                    "snapshot": {"dir": "s3://b/cache", "cron": "0 3 * * *"}
                }),
                Some(json!({"phase": "Ready"})),
            ),
        );
        assert_eq!((db.state, db.ready), (State::Ready, 2));
        assert_eq!(db.version.as_deref(), Some("1.34.1"));
        assert_eq!(db.connection.secret_name, "cache-auth");
        assert!(db.backups.store.is_none());
        let shell = Database {
            primary: Some("cache-1".to_owned()),
            ..db
        }
        .terminal();
        assert_eq!(shell.pod, "cache-1");
        assert_eq!(
            shell.command,
            [
                "sh",
                "-c",
                "REDISCLI_AUTH=\"$DFLY_requirepass\" exec redis-cli"
            ]
        );
    }

    #[test]
    fn snapshots_on_a_volume_are_not_backups() {
        let db = database(
            "shop",
            &store(
                json!({"replicas": 1, "snapshot": {"cron": "*/5 * * * *",
                    "persistentVolumeClaimSpec": {"storageClassName": "local-path",
                        "resources": {"requests": {"storage": "2Gi"}}}}}),
                Some(json!({"phase": "Configuring"})),
            ),
        );
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.storage.as_deref(), Some("2Gi"));
        assert!(db.backups.store.is_none());
        assert_eq!(db.app, None);
    }

    #[test]
    fn a_store_without_status_is_progressing_and_a_status_that_does_not_read_is_a_gap() {
        let spec = json!({"replicas": 1});
        let db = database("shop", &store(spec.clone(), None));
        assert_eq!((db.state, db.phase), (State::Progressing, None));
        for status in [json!("Ready"), json!({"phase": 3})] {
            let error = super::database("shop", &store(spec.clone(), Some(status))).unwrap_err();
            assert_eq!(error.name, "cache");
        }
    }

    #[test]
    fn a_store_that_does_not_read_is_an_error_for_that_object_alone() {
        for spec in [
            json!({"replicas": "two", "image": "docker.dragonflydb.io/dragonflydb/dragonfly:v1.34.1"}),
            Value::Null,
        ] {
            let error =
                super::database("shop", &store(spec, Some(json!({"phase": "Ready"})))).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("Dragonfly", "cache")
            );
        }
        let absent = object(json!({
            "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache", "namespace": "shop"}
        }));
        assert!(super::database("shop", &absent).is_err());
    }

    #[test]
    fn a_store_without_replicas_has_none() {
        let db = database("shop", &store(json!({}), None));
        assert_eq!(db.members, 0);
    }

    #[test]
    fn a_newer_operator_with_extra_fields_and_a_new_phase_still_reads() {
        let db = database(
            "shop",
            &store(
                json!({"replicas": 1, "futureSpec": {"a": 1}, "snapshot": {"futureSnapshot": true}}),
                Some(json!({"phase": "Hibernating", "futureStatus": 1})),
            ),
        );
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.phase.as_deref(), Some("Hibernating"));
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let store: DynamicObject = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/dragonfly-operator-v1.7.1/dragonfly.yaml"
        ))
        .unwrap();
        let db = database("shop", &store);
        assert_eq!((db.state, db.members), (State::Progressing, 2));
        assert!(db.resources.is_some());
    }

    #[test]
    fn a_phase_gives_no_readiness_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(json!({"phase": "Ready"}), conditions.as_ref());
            let db = database("shop", &store(json!({"replicas": 1}), Some(status)));
            assert_eq!(db.readiness, None, "{readiness:?}");
            assert_eq!(db.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }
}
