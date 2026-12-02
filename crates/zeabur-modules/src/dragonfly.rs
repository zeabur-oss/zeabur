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
//! Dragonfly writes snapshots to `spec.snapshot.dir` on the `spec.snapshot.cron` schedule, and on
//! shutdown. At start it loads the newest snapshot there [df-backups]. The folder is where the
//! store persists, not a separate copy, so Zeabur shows no backups for it.
//!
//! The Dragonfly server is under the Business Source License 1.1; the operator is Apache-2.0.
//!
//! [df-api]: https://github.com/dragonflydb/dragonfly-operator/blob/v1.7.1/api/v1alpha1/dragonfly_types.go
//! [df-backups]: https://www.dragonflydb.io/docs/managing-dragonfly/backups

use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::Deserialize;
use serde_json::Value;
use zeabur_kube::DynamicObject;
use zeabur_model::{Field, ViewGap};

use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State};
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled};

/// The operator release the view follows, named in a gap.
const VERSION: &str = "Dragonfly Operator v1.7.1";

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

/// The fields of a `Dragonfly` that Zeabur reads [df-api].
#[derive(Default, Deserialize)]
struct View {
    spec: Option<Spec>,
    #[serde(default)]
    status: Status,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Spec {
    /// `spec.replicas`.
    replicas: Field<i64>,
    /// `spec.image`.
    image: Field<String>,
    /// `spec.authentication`.
    authentication: Field<Authentication>,
    /// `spec.snapshot`.
    snapshot: Field<Snapshot>,
    /// `spec.resources`, as written.
    resources: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Authentication {
    password_from_secret: Option<SecretKey>,
}

#[derive(Default, Deserialize)]
struct SecretKey {
    name: Option<String>,
    key: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    persistent_volume_claim_spec: Option<ClaimSpec>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaimSpec {
    storage_class_name: Option<String>,
    resources: Option<ClaimResources>,
}

#[derive(Default, Deserialize)]
struct ClaimResources {
    requests: Option<std::collections::BTreeMap<String, IntOrString>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Status {
    /// `status.phase`.
    phase: Field<String>,
}

fn state(phase: Option<&str>, members: i64) -> State {
    match phase {
        Some("Ready") => databases::by_members(members, members),
        Some("Configuring" | "RollingUpdate" | "ResourcesCreated") | None => State::Progressing,
        Some("NotReady") => State::Degraded,
        Some(_) => State::Unknown,
    }
}

/// One `Dragonfly` as a database.
///
/// A field that does not read leaves out only what needs it: without `spec.replicas` or
/// `status.phase` the state is unknown, without `spec.authentication` there is no Secret to name.
/// `Database::unread` says which field.
///
/// # Errors
///
/// When the object is not a map of `spec` and `status`.
#[expect(
    clippy::too_many_lines,
    reason = "one object's fields, read top to bottom"
)]
pub fn database(namespace: &str, store: &DynamicObject) -> Result<Database, NotReadable> {
    let name = store.metadata.name.clone().unwrap_or_default();
    let view: View = read(store, VERSION)?;
    let (mut state_gaps, mut connection_gaps, mut shown_gaps) =
        (Vec::new(), Vec::new(), Vec::new());
    if view.spec.is_none() {
        for own in [&mut state_gaps, &mut connection_gaps, &mut shown_gaps] {
            own.push(ViewGap::unset("spec", VERSION));
        }
    }
    let spec = view.spec.unwrap_or_default();
    let replicas = spec
        .replicas
        .get("spec.replicas", VERSION, &mut state_gaps)
        .copied();
    let members = replicas.unwrap_or(1);
    let phase = view
        .status
        .phase
        .get("status.phase", VERSION, &mut state_gaps)
        .and_then(|p| filled(Some(p)));
    let state = if state_gaps.is_empty() {
        state(phase.as_deref(), members)
    } else {
        State::Unknown
    };
    let image = spec
        .image
        .get("spec.image", VERSION, &mut shown_gaps)
        .and_then(|i| filled(Some(i)));
    let claim = spec
        .snapshot
        .get("spec.snapshot", VERSION, &mut shown_gaps)
        .and_then(|s| s.persistent_volume_claim_spec.as_ref());
    let secret = spec
        .authentication
        .get("spec.authentication", VERSION, &mut connection_gaps)
        .and_then(|a| a.password_from_secret.as_ref());
    let password = (
        secret.and_then(|s| filled(s.name.as_ref())),
        secret
            .and_then(|s| filled(s.key.as_ref()))
            .unwrap_or_else(|| "password".to_owned()),
    );
    let storage = claim
        .and_then(|c| c.resources.as_ref())
        .and_then(|r| r.requests.as_ref())
        .and_then(|r| r.get("storage"))
        .and_then(databases::quantity);
    let storage_class = claim.and_then(|c| filled(c.storage_class_name.as_ref()));
    let unread: Vec<ViewGap> = unique(&[state_gaps, shown_gaps, connection_gaps].concat());
    Ok(Database {
        origin: zeabur_model::Origin::complete(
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
        phase,
        message: None,
        members,
        ready: if state == State::Ready { members } else { 0 },
        primary: None,
        version: image
            .as_deref()
            .and_then(databases::tag)
            .map(|t| t.trim_start_matches('v').to_owned()),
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
            secret: password.0.clone().unwrap_or_default(),
            username_key: None,
            password_key: password.1.clone(),
            options: None,
        },
        app: password.0.map(|secret| AppUser {
            username: "default".to_owned(),
            database: None,
            secret,
            password_key: password.1,
        }),
        backups: Backups::default(),
        created_at: store.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(store),
        pods: Vec::new(),
        restored: databases::restored(store),
        unmanaged: false,
        unread,
        unreadable: None,
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn database(namespace: &str, store: &DynamicObject) -> Database {
        super::database(namespace, store).unwrap()
    }

    #[test]
    fn no_phase_yet_is_starting_and_an_unknown_phase_is_unknown() {
        assert_eq!(state(None, 1), State::Progressing);
        assert_eq!(state(Some("ANewPhase"), 1), State::Unknown);
    }

    #[test]
    fn snapshots_in_a_bucket_are_not_backups() {
        let db = database(
            "shop",
            &object(serde_json::json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop"},
                "spec": {
                    "replicas": 2,
                    "image": "docker.dragonflydb.io/dragonflydb/dragonfly:v1.34.1",
                    "args": ["--s3_endpoint=s3.example.com"],
                    "env": [{"name": "AWS_SECRET_ACCESS_KEY", "valueFrom": {"secretKeyRef": {
                        "name": "cache-backups-s3", "key": "AWS_SECRET_ACCESS_KEY"}}}],
                    "authentication": {"passwordFromSecret": {"name": "cache-auth", "key": "password"}},
                    "snapshot": {"dir": "s3://b/cache", "cron": "0 3 * * *"}
                },
                "status": {"phase": "Ready"}
            })),
        );
        assert_eq!((db.state, db.ready), (State::Ready, 2));
        assert_eq!(db.version.as_deref(), Some("1.34.1"));
        assert_eq!(db.connection.secret, "cache-auth");
        assert!(db.backups.store.is_none());
    }

    #[test]
    fn snapshots_on_a_volume_are_not_backups() {
        let db = database(
            "shop",
            &object(serde_json::json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop"},
                "spec": {"snapshot": {"cron": "*/5 * * * *", "persistentVolumeClaimSpec": {
                    "storageClassName": "local-path",
                    "resources": {"requests": {"storage": "2Gi"}}}}},
                "status": {"phase": "Configuring"}
            })),
        );
        assert_eq!(db.state, State::Progressing);
        assert_eq!(db.storage.as_deref(), Some("2Gi"));
        assert!(db.backups.store.is_none());
        assert_eq!(db.app, None);
    }

    #[test]
    fn a_field_of_another_shape_still_lists_the_store_and_leaves_out_what_needs_it() {
        let broken = object(serde_json::json!({
            "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache", "namespace": "shop"},
            "spec": {"replicas": "two",
                     "image": "docker.dragonflydb.io/dragonflydb/dragonfly:v1.34.1"},
            "status": {"phase": "Ready"}
        }));
        let db = database("shop", &broken);
        assert_eq!(db.name, "cache");
        assert_eq!(db.unreadable, None);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.version.as_deref(), Some("1.34.1"));
        assert_eq!(db.unread.len(), 1);
        assert_eq!(db.unread[0].path, "spec.replicas");
        assert_eq!(db.unread[0].version, "Dragonfly Operator v1.7.1");
    }

    #[test]
    fn a_store_without_a_spec_is_unknown_not_empty() {
        let mut store = object(serde_json::json!({
            "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache", "namespace": "shop"},
            "status": {"phase": "Ready"}
        }));
        store.data["spec"] = Value::Null;
        let db = database("shop", &store);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.unread, [ViewGap::unset("spec", VERSION)]);
        let absent = object(serde_json::json!({
            "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache", "namespace": "shop"}
        }));
        assert_eq!(
            database("shop", &absent).unread,
            [ViewGap::unset("spec", VERSION)]
        );
    }

    #[test]
    fn a_newer_operator_with_extra_fields_and_a_new_phase_still_reads() {
        let db = database(
            "shop",
            &object(serde_json::json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop"},
                "spec": {"replicas": 1, "futureSpec": {"a": 1},
                         "snapshot": {"futureSnapshot": true}},
                "status": {"phase": "Hibernating", "futureStatus": 1}
            })),
        );
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.phase.as_deref(), Some("Hibernating"));
    }
}
