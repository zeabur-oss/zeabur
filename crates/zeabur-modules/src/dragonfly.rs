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
//!
//! After generating, `BTreeMap<String, IntOrString>` is replaced with `BTreeMap<String, Quantity>`
//! (and `pub use crate::Quantity;` added to the generated `prelude`), because the integer of
//! `IntOrString` is 32 bits and a quantity is not.
//!
//! [df-api]: https://github.com/dragonflydb/dragonfly-operator/blob/v1.7.1/api/v1alpha1/dragonfly_types.go
//! [df-backups]: https://www.dragonflydb.io/docs/managing-dragonfly/backups

pub mod crd;

use zeabur_kube::DynamicObject;

use self::crd::dragonflies::Dragonfly;
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State};
use crate::{Module, NotReadable, Read, filled, try_parsed};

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

fn state(phase: Option<&str>, members: i64) -> State {
    match phase {
        Some("Ready") => databases::by_members(members, members),
        Some("Configuring" | "RollingUpdate" | "ResourcesCreated") => State::Progressing,
        Some("NotReady") => State::Degraded,
        Some(_) | None => State::Unknown,
    }
}

/// One `Dragonfly` as a database.
///
/// The object is the cluster port's answer, which becomes typed here; it also stays as read for
/// [`Database::object`], so an edit starts from every field the store has.
///
/// # Errors
///
/// When one of the objects does not read as its kind.
pub fn database(namespace: &str, object: &DynamicObject) -> Result<Database, NotReadable> {
    let store: Dragonfly = try_parsed(object)?;
    let name = store.metadata.name.clone().unwrap_or_default();
    let spec = &store.spec;
    let members = spec.replicas.map_or(1, i64::from);
    let phase = filled(store.status.as_ref().and_then(|s| s.phase.as_ref()));
    let state = state(phase.as_deref(), members);
    let image = filled(spec.image.as_ref());
    let claim = spec
        .snapshot
        .as_ref()
        .and_then(|s| s.persistent_volume_claim_spec.as_ref());
    let password_ref = spec
        .authentication
        .as_ref()
        .and_then(|a| a.password_from_secret.as_ref());
    let password = (
        password_ref.and_then(|r| filled(r.name.as_ref())),
        password_ref
            .and_then(|r| filled(Some(&r.key)))
            .unwrap_or_else(|| "password".to_owned()),
    );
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
        storage: claim
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .and_then(databases::quantity),
        storage_class: claim.and_then(|c| filled(c.storage_class_name.as_ref())),
        claims: Vec::new(),
        resources: spec
            .resources
            .as_ref()
            .and_then(|r| serde_json::to_value(r).ok()),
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
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(object),
        unmanaged: false,
        unreadable: None,
        name,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn database(namespace: &str, object: &DynamicObject) -> Database {
        super::database(namespace, object).unwrap()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_resource_quantity_written_as_a_large_integer_still_reads() {
        let db = database(
            "shop",
            &object(serde_json::json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop"},
                "spec": {
                    "replicas": 1,
                    "resources": {"limits": {"memory": 4_294_967_296_u64}}
                },
                "status": {"phase": "Ready"}
            })),
        );
        assert!(db.unreadable.is_none());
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
}
