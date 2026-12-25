//! What Zeabur writes for a `MariaDB`: the scheduled `Backup`, a `Backup` now, and edits of the
//! database's spec.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::crd::{
    Backup, BackupSpec, BackupStorage, Capabilities, MariaDbRef, PodMetadata, PodSecurityContext,
    S3, Schedule, SeccompProfile, SecretKeySelector, SecurityContext, Tls,
};
use crate::database_backups::{Names, Target};
use crate::databases::Store;
use crate::merge_patch::{Json, Object, SizeEdit, set, spec_of};

/// The label of a catalogue template's Pods.
const TEMPLATE_LABEL: &str = "templates.zeabur.com/template";

/// The user and group of mariadb-operator's backup Jobs.
const USER: i64 = 999;

/// mariadb-operator's S3 storage: the endpoint without its scheme, TLS from it.
fn storage(
    bucket: &str,
    prefix: &str,
    endpoint: &str,
    region: &str,
    secret: &str,
) -> BackupStorage {
    let host = endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"))
        .unwrap_or(endpoint)
        .trim_end_matches('/');
    let key = |key: &str| SecretKeySelector {
        name: Some(secret.to_owned()),
        key: Some(key.to_owned()),
    };
    BackupStorage {
        s3: Some(S3 {
            bucket: bucket.to_owned(),
            prefix: Some(prefix.to_owned()),
            endpoint: host.to_owned(),
            region: Some(
                if region.is_empty() {
                    "us-east-1"
                } else {
                    region
                }
                .to_owned(),
            ),
            tls: Some(Tls {
                enabled: Some(endpoint.starts_with("https://")),
            }),
            access_key_id_secret_key_ref: Some(key("AWS_ACCESS_KEY_ID")),
            secret_access_key_secret_key_ref: Some(key("AWS_SECRET_ACCESS_KEY")),
        }),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodLabels {
    #[serde(default)]
    pod_metadata: Option<LabelsView>,
}

#[derive(Debug, Default, Deserialize)]
struct LabelsView {
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
}

/// The labels of a backup's Pods: `app.kubernetes.io/component: backup`, and the template label of
/// the database's Pods, so that a catalogue template's NetworkPolicies let them reach the
/// database and the backup store.
fn backup_pods(object: &Json) -> PodMetadata {
    let template = spec_of::<PodLabels>(object)
        .ok()
        .and_then(|s| s.pod_metadata?.labels?.remove(TEMPLATE_LABEL))
        .filter(|value| !value.is_empty());
    let mut labels = BTreeMap::from([(
        "app.kubernetes.io/component".to_owned(),
        "backup".to_owned(),
    )]);
    labels.extend(template.map(|t| (TEMPLATE_LABEL.to_owned(), t)));
    PodMetadata { labels }
}

/// A `Backup` of the database `database`, `object` as written, named `name`, its Pods restricted.
fn backup_of(database: &str, object: &Json, name: &str, storage: BackupStorage) -> Backup {
    Backup::new(
        name,
        BackupSpec {
            maria_db_ref: MariaDbRef {
                name: database.to_owned(),
            },
            schedule: None,
            max_retention: None,
            storage,
            compression: Some("gzip".to_owned()),
            pod_metadata: Some(backup_pods(object)),
            pod_security_context: Some(PodSecurityContext {
                run_as_non_root: Some(true),
                run_as_user: Some(USER),
                run_as_group: Some(USER),
                fs_group: Some(USER),
                fs_group_change_policy: Some("OnRootMismatch".to_owned()),
                seccomp_profile: Some(SeccompProfile {
                    type_: "RuntimeDefault".to_owned(),
                }),
            }),
            security_context: Some(SecurityContext {
                allow_privilege_escalation: Some(false),
                capabilities: Some(Capabilities {
                    drop: vec!["ALL".to_owned()],
                }),
            }),
        },
    )
}

/// The scheduled `Backup` of the database `database`, `object` as written, paused when `suspend`.
#[must_use]
pub fn scheduled_backup(database: &str, object: &Json, target: &Target, suspend: bool) -> Backup {
    let names = Names::of(database);
    let mut backup = backup_of(
        database,
        object,
        &names.schedule,
        storage(
            target.bucket.trim(),
            &target.folder(database),
            target.endpoint.trim(),
            target.region.trim(),
            &names.secret,
        ),
    );
    backup.spec.schedule = Some(Schedule {
        cron: target.time.cron(false),
        suspend: suspend.then_some(true),
    });
    backup.spec.max_retention = Some(format!("{}h", u64::from(target.keep_days) * 24));
    backup
}

/// One `Backup` of the database `database`, `object` as written, now, named `name`, to `store`.
#[must_use]
pub fn backup(database: &str, object: &Json, store: Option<&Store>, name: &str) -> Backup {
    let (bucket, prefix) =
        crate::database_backups::split_destination(store.and_then(|s| s.destination.as_deref()));
    let secret = store
        .and_then(|s| s.secret_name.clone())
        .unwrap_or_else(|| Names::of(database).secret);
    backup_of(
        database,
        object,
        name,
        storage(
            &bucket,
            &prefix,
            store
                .and_then(|s| s.endpoint.as_deref())
                .unwrap_or_default(),
            store.and_then(|s| s.region.as_deref()).unwrap_or_default(),
            &secret,
        ),
    )
}

/// The fields of a `MariaDB`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEdit {
    /// Its image, including the digest if pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How many members it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// Its replication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replication: Option<ReplicationEdit>,
    /// What each member asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Json>,
    /// Each member's volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<SizeEdit>,
    /// The ServiceAccount its Pods run as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_account_name: Option<String>,
    /// Where `root`'s password is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_password_secret_key_ref: Option<PasswordEdit>,
    /// Where the app user's password is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_secret_key_ref: Option<PasswordEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// Where a password is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordEdit {
    /// The Secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Whether the operator makes the password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate: Option<bool>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// Whether a `MariaDB` replicates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicationEdit {
    /// Whether it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The ServiceAccount a catalogue template gives the Pods of the database `name`.
#[must_use]
pub fn workload_account(name: &str) -> String {
    format!("{name}-workload")
}

/// `spec.bootstrapFrom` of a copy.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BootstrapFrom {
    backup_ref: MariaDbRef,
    target_recovery_time: String,
}

/// The spec of the copy `name` of `source` that starts from the `Backup` `backup` as it was at
/// `point`.
///
/// The dump holds the original's `root` password, which the copy reads from the Secret `root`; the
/// app user's is in `app`. A database made from the catalogue owns its Pods' ServiceAccount, so
/// the copy names one of its own, to outlive the original; another account stays.
///
/// # Errors
///
/// When a field does not serialize.
pub fn restore(
    spec: &mut ClusterEdit,
    source: &str,
    name: &str,
    (root, app): (String, String),
    backup: &str,
    point: &str,
) -> Result<(), serde_json::Error> {
    spec.rest.remove("suspend");
    if spec.service_account_name.as_deref() == Some(workload_account(source).as_str()) {
        spec.service_account_name = Some(workload_account(name));
    }
    if let Some(password) = &mut spec.root_password_secret_key_ref {
        password.name = Some(root);
        password.generate = Some(false);
    }
    if let Some(password) = &mut spec.password_secret_key_ref {
        *password = PasswordEdit {
            name: Some(app),
            key: Some("password".to_owned()),
            generate: Some(false),
            rest: Object::new(),
        };
    }
    set(
        &mut spec.rest,
        "bootstrapFrom",
        &BootstrapFrom {
            backup_ref: MariaDbRef {
                name: backup.to_owned(),
            },
            target_recovery_time: point.to_owned(),
        },
    )
}

/// The database with `members`, replicating when more than one, `resources` when given, and
/// volumes of `storage`.
pub fn reshape(spec: &mut ClusterEdit, members: i64, resources: Option<Json>, storage: &str) {
    spec.replicas = Some(members);
    if members > 1 {
        spec.replication.get_or_insert_default().enabled = Some(true);
    }
    if resources.is_some() {
        spec.resources = resources;
    }
    spec.storage.get_or_insert_default().size = Some(storage.to_owned());
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;
    use crate::database_backups::DEFAULT_TIME;

    fn object() -> Json {
        json!({"spec": {"podMetadata": {"labels": {TEMPLATE_LABEL: "wordpress"}}}})
    }

    #[test]
    fn a_scheduled_backup_keeps_its_days_and_the_template_label() {
        let target = Target {
            endpoint: "http://s3.test:8333".to_owned(),
            bucket: "backups".to_owned(),
            path: String::new(),
            region: String::new(),
            access_key: String::new(),
            secret_key: String::new(),
            destination: None,
            time: DEFAULT_TIME,
            keep_days: 3,
        };
        let spec =
            to_value(scheduled_backup("db", &object(), &target, false)).unwrap()["spec"].clone();
        assert_eq!(spec["schedule"], json!({"cron": "0 3 * * *"}));
        assert_eq!(spec["maxRetention"], "72h");
        assert_eq!(spec["storage"]["s3"]["endpoint"], "s3.test:8333");
        assert_eq!(spec["storage"]["s3"]["prefix"], "db");
        assert_eq!(spec["storage"]["s3"]["tls"], json!({"enabled": false}));
        assert_eq!(
            spec["podMetadata"],
            json!({"labels": {"app.kubernetes.io/component": "backup", TEMPLATE_LABEL: "wordpress"}})
        );
    }

    #[test]
    fn a_backup_now_goes_where_the_backups_go() {
        let store = Store {
            name: "db-scheduled".to_owned(),
            destination: Some("s3://backups/db".to_owned()),
            endpoint: Some("https://s3.test".to_owned()),
            secret_name: Some("db-backups-s3".to_owned()),
            region: Some("eu".to_owned()),
            retention: None,
            in_use: true,
        };
        let spec =
            to_value(backup("db", &object(), Some(&store), "db-20261023-010203")).unwrap()["spec"]
                .clone();
        assert_eq!(spec["mariaDbRef"], json!({"name": "db"}));
        assert_eq!(spec["storage"]["s3"]["bucket"], "backups");
        assert_eq!(spec["storage"]["s3"]["region"], "eu");
        assert_eq!(spec["storage"]["s3"]["tls"], json!({"enabled": true}));
        assert!(spec.get("schedule").is_none());
    }
}
