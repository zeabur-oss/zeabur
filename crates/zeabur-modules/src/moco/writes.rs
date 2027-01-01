//! What Zeabur writes for a MOCO `MySQLCluster`: the `BackupPolicy` the cluster names, and edits of
//! the cluster's spec.

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::ServiceAccount;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::{Deserialize, Serialize};

use super::APP_SECRET;
use super::crd::{
    BackupPolicy, BackupPolicySpec, BucketConfig, ClaimResources, ClaimSpec, EnvFromSource,
    Ephemeral, EphemeralClaim, JobConfig, SecretRef, WorkVolume,
};
use crate::changes::{Changes, Edit, created};
use crate::database_backups::{
    KeysSecret, Names, Target, key_changes, own_schedule, split_destination, write,
};
use crate::database_restore::{Copy, KeptSecret, Start, StoredBackup, account, database};
use crate::databases::{Database, labelled};
use crate::merge_patch::{ClaimEdit, Json, Object, set, spec_of};

/// The claim template of the data volume.
const DATA: &str = "mysql-data";

/// The settings of a backup or restore Job: the bucket, the keys Secret as AWS variables, and a
/// scratch volume as big as the data, `storage`.
///
/// It asks for less than the upstream default, 4 CPUs and 4 GiB, which leaves the Job Pending on a
/// small node.
fn job_config(
    account: String,
    bucket: &str,
    endpoint: &str,
    secret: String,
    storage: Option<&str>,
    storage_class: Option<&str>,
) -> JobConfig {
    JobConfig {
        service_account_name: Some(account),
        bucket_config: BucketConfig {
            bucket_name: bucket.to_owned(),
            endpoint_url: (!endpoint.is_empty()).then(|| endpoint.to_owned()),
            use_path_style: Some(true),
        },
        env_from: vec![EnvFromSource {
            secret_ref: Some(SecretRef { name: Some(secret) }),
        }],
        threads: Some(2),
        cpu: Some("500m".to_owned()),
        memory: Some("1Gi".to_owned()),
        work_volume: Some(WorkVolume {
            ephemeral: Some(Ephemeral {
                volume_claim_template: Some(EphemeralClaim {
                    spec: Some(ClaimSpec {
                        access_modes: vec!["ReadWriteOnce".to_owned()],
                        storage_class_name: storage_class
                            .filter(|c| !c.is_empty())
                            .map(str::to_owned),
                        resources: Some(ClaimResources {
                            requests: BTreeMap::from([(
                                "storage".to_owned(),
                                IntOrString::String(storage.unwrap_or("10Gi").to_owned()),
                            )]),
                        }),
                    }),
                }),
            }),
        }),
    }
}

/// The `BackupPolicy` of the cluster `name`, whose data volume is `storage`.
///
/// Its Jobs run as the ServiceAccount Zeabur makes for them.
/// <https://cybozu-go.github.io/moco/backup.html>
#[must_use]
pub fn policy(
    name: &str,
    storage: Option<&str>,
    storage_class: Option<&str>,
    target: &Target,
) -> BackupPolicy {
    let names = Names::of(name);
    BackupPolicy::new(
        &names.store,
        BackupPolicySpec {
            schedule: target.time.cron(false),
            time_zone: Some("Etc/UTC".into()),
            concurrency_policy: Some("Forbid".to_owned()),
            job_config: job_config(
                names.account,
                target.bucket.trim(),
                target.endpoint.trim(),
                names.secret,
                storage,
                storage_class,
            ),
        },
    )
}

/// The fields of a `MySQLCluster`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEdit {
    /// How many members it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// The `BackupPolicy` that backs it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_policy_name: Option<String>,
    /// Each member's pod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_template: Option<PodTemplateEdit>,
    /// Each member's claims.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_claim_templates: Option<Vec<ClaimTemplateEdit>>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A member's pod.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodTemplateEdit {
    /// Its spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<PodSpecEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A member's pod spec.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodSpecEdit {
    /// Its containers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<Vec<ContainerEdit>>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A container.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerEdit {
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its image, including the digest if pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// What it asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Json>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A member's claim.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimTemplateEdit {
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<NameEdit>,
    /// Its spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<ClaimEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// A name in metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameEdit {
    /// The name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// `spec.restore` of a copy.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Restore {
    source_name: String,
    source_namespace: String,
    #[serde(rename = "restorePoint")]
    point: String,
    job_config: JobConfig,
}

/// The spec of a copy of `source` in `namespace` restored to `backup`, read where it is, by a Job
/// that runs as `account`, without the original's backups.
///
/// # Errors
///
/// When a field does not serialize.
pub fn restore(
    spec: &mut ClusterEdit,
    source: &Database,
    namespace: &str,
    account: String,
    backup: &StoredBackup,
) -> Result<(), serde_json::Error> {
    let store = source.backups.store.as_ref();
    let (bucket, _) = split_destination(Some(&backup.place.destination));
    spec.backup_policy_name = None;
    spec.rest.remove("offline");
    set(
        &mut spec.rest,
        "restore",
        &Restore {
            source_name: source.id.name.clone(),
            source_namespace: namespace.to_owned(),
            point: backup.from.clone(),
            job_config: job_config(
                account,
                &bucket,
                backup.place.endpoint.as_deref().unwrap_or_default(),
                store
                    .and_then(|s| s.secret_name.clone())
                    .unwrap_or_else(|| Names::of(&source.id.name).secret),
                source.overview.storage.as_deref(),
                source.overview.storage_class.as_deref(),
            ),
        },
    )
}

/// The cluster with `members`, `resources` for `mysqld` when given, and a data claim of `storage`.
pub fn reshape(spec: &mut ClusterEdit, members: i64, resources: Option<Json>, storage: &str) {
    spec.replicas = Some(members);
    if let Some(resources) = resources {
        let mut containers = spec
            .pod_template
            .as_ref()
            .and_then(|t| t.spec.as_ref())
            .and_then(|s| s.containers.clone())
            .unwrap_or_default();
        let mysqld = Some("mysqld");
        if containers.iter().any(|c| c.name.as_deref() == mysqld) {
            for container in containers
                .iter_mut()
                .filter(|c| c.name.as_deref() == mysqld)
            {
                container.resources = Some(resources.clone());
            }
        } else {
            containers.push(ContainerEdit {
                name: mysqld.map(str::to_owned),
                image: None,
                resources: Some(resources),
                rest: Object::new(),
            });
        }
        spec.pod_template
            .get_or_insert_default()
            .spec
            .get_or_insert_default()
            .containers = Some(containers);
    }
    let mut templates = spec.volume_claim_templates.take().unwrap_or_default();
    for template in templates
        .iter_mut()
        .filter(|t| t.metadata.as_ref().and_then(|m| m.name.as_deref()) == Some(DATA))
    {
        template.spec.get_or_insert_default().ask_for(storage);
    }
    spec.volume_claim_templates = Some(templates);
}

/// The Jobs' account, the keys Secret, and the policy that the cluster then names.
pub(crate) fn set_up_backups(
    database: &Database,
    target: &Target,
    current: Option<&Target>,
    keys: KeysSecret,
) -> Changes {
    let name = database.id.name.as_str();
    let names = Names::of(name);
    let mut changes = Vec::new();
    if current.is_none() {
        let account = ServiceAccount {
            metadata: ObjectMeta {
                name: Some(names.account),
                ..ObjectMeta::default()
            },
            ..ServiceAccount::default()
        };
        changes.push(created(&labelled(account, name), "ServiceAccount")?);
    }
    changes.extend(key_changes(database, target, keys)?);
    let policy = |target: &Target| {
        policy(
            name,
            database.overview.storage.as_deref(),
            database.overview.storage_class.as_deref(),
            target,
        )
    };
    let before = current.map(|c| {
        let mut before = policy(c);
        before.spec.time_zone = own_schedule(database).and_then(|s| s.time_zone.clone());
        before
    });
    changes.extend(write(database, policy(target), before.as_ref())?);
    changes.extend(database.edit(|spec: &mut ClusterEdit| {
        spec.backup_policy_name = Some(names.store);
    })?);
    Ok(changes)
}

/// The cluster without its policy: MOCO then deletes the backup `CronJob`. The policy stays.
pub(crate) fn stop_backups(database: &Database) -> Changes {
    let edit = database.edit(|spec: &mut ClusterEdit| spec.backup_policy_name = None)?;
    Ok(Vec::from_iter(edit))
}

/// The account of the restore Job, and the copy.
pub(crate) fn restored(
    source: &Database,
    namespace: &str,
    name: &str,
    mut metadata: ObjectMeta,
    start: &Start,
) -> Result<Copy, serde_json::Error> {
    let Start::Backup(backup) = start else {
        return Ok(Copy::default());
    };
    let mut spec = spec_of(&source.object)?;
    let job = format!("{name}-restore");
    restore(&mut spec, source, namespace, job.clone(), backup)?;
    let app = metadata
        .annotations
        .as_mut()
        .and_then(|annotations| annotations.get_mut(APP_SECRET))
        .map(|secret| {
            let into = format!("{name}-app");
            KeptSecret {
                from: std::mem::replace(secret, into.clone()),
                into,
            }
        });
    Ok(Copy {
        objects: vec![
            // MOCO binds the Job's account to a Role of its own and the Job reads the cluster
            // through it, so its token stays mounted.
            serde_json::to_value(account(name, job, None))?,
            database(source, metadata, &spec)?,
        ],
        kept: app.into_iter().collect(),
    })
}

/// The `mysqld` container.
fn server(spec: &mut ClusterEdit) -> Option<&mut ContainerEdit> {
    let containers = spec
        .pod_template
        .as_mut()?
        .spec
        .as_mut()?
        .containers
        .as_mut()?;
    containers
        .iter_mut()
        .find(|c| c.name.as_deref() == Some("mysqld"))
}

/// The server image that `object` runs.
pub(crate) fn image(object: &Json) -> Option<String> {
    server(&mut spec_of(object).ok()?)?.image.take()
}

/// `database` with the server image `image`.
pub(crate) fn set_image(database: &Database, image: &str) -> Edit {
    database.edit(|spec| {
        if let Some(server) = server(spec) {
            server.image = Some(image.to_owned());
        }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;

    #[test]
    fn reshaping_sets_mysqld_and_the_data_claim() {
        let mut spec: ClusterEdit = from_value(json!({
            "replicas": 1,
            "podTemplate": {"spec": {"containers": [{"name": "mysqld", "image": "m"}]}},
            "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"}, "spec": {"resources": {}}}],
        }))
        .unwrap();
        let resources = json!({"requests": {"cpu": "500m"}, "limits": {"memory": "1Gi"}});
        reshape(&mut spec, 3, Some(resources.clone()), "8Gi");
        let shaped = to_value(&spec).unwrap();
        assert_eq!(shaped["replicas"], 3);
        assert_eq!(
            shaped["podTemplate"]["spec"]["containers"][0],
            json!({"name": "mysqld", "image": "m", "resources": resources})
        );
        assert_eq!(
            shaped["volumeClaimTemplates"][0]["spec"]["resources"]["requests"]["storage"],
            "8Gi"
        );
    }
}
