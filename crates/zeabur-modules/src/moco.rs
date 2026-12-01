//! MOCO: MySQL clusters from `MySQLCluster` objects, and their backups to S3 [moco-usage].
//!
//! # As a database
//!
//! A `MySQLCluster` runs the StatefulSet `moco-<cluster>`, whose pods MOCO labels with
//! `app.kubernetes.io/name: mysql` and `app.kubernetes.io/instance: <cluster>`. Writes go through
//! the Service `moco-<cluster>-primary` on port 3306. Each member keeps its data in the claim
//! `mysql-data-moco-<cluster>-<n>`. `status.conditions` has `Initialized`, `Available` and
//! `Healthy`, and `status.syncedReplicas` counts the members in sync, the primary with them
//! [moco-crd]. `status.reconcileInfo.generation` is the generation of the last reconciliation
//! [moco-types], which the kstatus generic rule compares in place of `observedGeneration`
//! [kstatus-generic]. MOCO keeps its users' passwords in the Secret `moco-<cluster>`.
//! `moco-writable` (`WRITABLE_PASSWORD`) may create databases and users [moco-usage].
//!
//! # The app database
//!
//! MOCO makes no database. Zeabur's create plan adds the Job `<cluster>-app-setup`, which connects
//! as `moco-writable` and makes a database and a user of the same name, with access to that
//! database only. The annotations `zeabur.com/app-database` and `zeabur.com/app-secret` name the
//! database and the Secret that holds the user's password, key `password`. Services connect as
//! that user. A cluster without the annotations connects as `moco-writable`.
//!
//! # Backups
//!
//! `spec.backupPolicyName` names a `BackupPolicy`: the schedule, the bucket and the Job's
//! settings. MOCO runs it as the CronJob `moco-backup-<cluster>`; each backup is one of its Jobs.
//! MOCO keeps every backup: it has no retention [moco-backup]. `status.backup.time` is when the
//! last backup was taken, which a restore of it names as `spec.restore.restorePoint`.
//!
//!
//! After generating, `BTreeMap<String, IntOrString>` is replaced with `BTreeMap<String, Quantity>`
//! (and `pub use crate::Quantity;` added to the generated `prelude`), because the integer of
//! `IntOrString` is 32 bits and a quantity is not.
//!
//! [moco-usage]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md
//! [moco-crd]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/crd_mysqlcluster_v1beta2.md
//! [moco-backup]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/backup.md
//! [moco-types]: https://github.com/cybozu-go/moco/blob/v0.37.0/api/v1beta2/mysqlcluster_types.go
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;

use k8s_openapi::api::batch::v1::Job;
use zeabur_kube::DynamicObject;
use zeabur_model::kernel::names::LABEL_DATABASE as DATABASE_LABEL;
use zeabur_model::readiness::{self, Condition, GenericStatus, Status};

use self::crd::backuppolicies::BackupPolicy;
use self::crd::mysqlclusters::{
    MySqlCluster, MySqlClusterPodTemplateSpecContainers, MySqlClusterStatusConditions,
    MySqlClusterStatusConditionsStatus, MySqlClusterVolumeClaimTemplates,
};
use crate::backups::{Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State, Store};
use crate::{Module, NotReadable, Read, filled, try_parsed, wire_name};

/// The module.
pub static MODULE: Module = Module {
    id: "moco",
    component: Some("moco"),
    capability: "mysql",
    reads: &[CLUSTERS, BACKUP_POLICIES],
    http: &[],
};

/// `moco.cybozu.com/v1beta2` `MySQLCluster`, in the project's namespace.
pub const CLUSTERS: Read = Read {
    group: "moco.cybozu.com",
    version: "v1beta2",
    resource: "mysqlclusters",
    kind: "MySQLCluster",
};

/// `moco.cybozu.com/v1beta2` `BackupPolicy`, in the project's namespace.
pub const BACKUP_POLICIES: Read = Read {
    group: "moco.cybozu.com",
    version: "v1beta2",
    resource: "backuppolicies",
    kind: "BackupPolicy",
};

/// MOCO's user that may create databases and users.
pub const WRITABLE: &str = "moco-writable";
/// The key of `moco-writable`'s password in the Secret `moco-<cluster>`.
pub const WRITABLE_KEY: &str = "WRITABLE_PASSWORD";

/// A condition of the `MySQLCluster`, by its type.
fn condition<'a>(
    cluster: &'a MySqlCluster,
    kind: &str,
) -> Option<&'a MySqlClusterStatusConditions> {
    cluster
        .status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|c| c.r#type == kind)
}

/// The state of a `MySQLCluster`: paused while `spec.offline` holds, else the kstatus generic
/// rule with `status.reconcileInfo.generation` as the observed generation, then its conditions.
fn state(cluster: &MySqlCluster, members: i64, ready: i64) -> State {
    if cluster.spec.offline == Some(true) {
        return State::Paused;
    }
    let status = GenericStatus {
        observed_generation: cluster
            .status
            .as_ref()
            .and_then(|s| s.reconcile_info.as_ref())
            .and_then(|r| r.generation),
        conditions: cluster
            .status
            .iter()
            .flat_map(|s| s.conditions.iter().flatten())
            .map(|c| Condition {
                type_: c.r#type.clone(),
                status: wire_name(&c.status).unwrap_or_default(),
                reason: Some(c.reason.clone()),
                message: Some(c.message.clone()),
            })
            .collect(),
    };
    let holds = |kind: &str| {
        status
            .conditions
            .iter()
            .any(|c| c.type_ == kind && c.status == "True")
    };
    match readiness::generic(&cluster.metadata, &status)
        .readiness
        .status
    {
        Status::InProgress => State::Progressing,
        Status::Current if holds("Healthy") => databases::by_members(members, ready),
        Status::Current if holds("Available") => State::Degraded,
        Status::Current if !holds("Initialized") => State::Progressing,
        Status::Current | Status::Failed => State::Failed,
    }
}

fn mysqld(cluster: &MySqlCluster) -> Option<&MySqlClusterPodTemplateSpecContainers> {
    cluster
        .spec
        .pod_template
        .spec
        .containers
        .iter()
        .flatten()
        .find(|c| c.name.as_deref() == Some("mysqld"))
}

/// The annotation naming the app database and its user.
pub const APP_DATABASE: &str = "zeabur.com/app-database";
/// The annotation naming the Secret that holds the app user's password, key `password`.
pub const APP_SECRET: &str = "zeabur.com/app-secret";

fn app_user(cluster: &MySqlCluster) -> Option<AppUser> {
    let annotations = cluster.metadata.annotations.as_ref()?;
    let database = annotations.get(APP_DATABASE)?;
    Some(AppUser {
        username: database.clone(),
        database: Some(database.clone()),
        secret: annotations.get(APP_SECRET)?.clone(),
        password_key: "password".to_owned(),
    })
}

/// The state with the app setup Job: progressing while it runs, failed when it failed.
fn with_setup(state: State, name: &str, jobs: &[Job]) -> (State, Option<String>) {
    let setup = format!("{name}-app-setup");
    let Some(job) = jobs
        .iter()
        .find(|j| j.metadata.name.as_deref() == Some(&setup))
    else {
        return (state, None);
    };
    if databases::job_condition(job, "Complete").is_some() || state != State::Ready {
        (state, None)
    } else if databases::job_condition(job, "Failed").is_some() {
        (
            State::Failed,
            Some(format!(
                "The Job {setup} could not make the app database. Its logs say why."
            )),
        )
    } else {
        (State::Progressing, None)
    }
}

fn data_claim(cluster: &MySqlCluster) -> Option<&MySqlClusterVolumeClaimTemplates> {
    cluster
        .spec
        .volume_claim_templates
        .iter()
        .find(|c| c.metadata.name.as_deref() == Some("mysql-data"))
}

/// When the last backup was taken, from `status.backup.time`.
fn last_backup(cluster: &MySqlCluster) -> Option<String> {
    filled(cluster.status.as_ref()?.backup.as_ref().map(|b| &b.time))
}

fn backups_of(
    namespace: &str,
    cluster: &MySqlCluster,
    name: &str,
    state: State,
    policies: &[BackupPolicy],
    jobs: &[Job],
) -> Backups {
    // A policy Zeabur made stays when backups are turned off, and the cluster no longer names it.
    let named = filled(cluster.spec.backup_policy_name.as_ref());
    let made_for = |p: &BackupPolicy| {
        let labels = p.metadata.labels.as_ref();
        labels
            .and_then(|l| l.get(DATABASE_LABEL))
            .is_some_and(|database| database == name)
    };
    let policy = policies.iter().find(|p| {
        named.as_ref().map_or_else(
            || made_for(p),
            |wanted| p.metadata.name.as_ref() == Some(wanted),
        )
    });
    let Some(wanted) = named
        .clone()
        .or_else(|| policy.and_then(|p| p.metadata.name.clone()))
    else {
        // A backup taken before the policy went is still in its bucket.
        return Backups {
            stored: last_backup(cluster).is_some(),
            ..Backups::default()
        };
    };
    let config = policy.map(|p| &p.spec.job_config);
    let bucket = config.map(|c| &c.bucket_config);
    let store = Store {
        name: wanted.clone(),
        destination: bucket
            .and_then(|b| filled(Some(&b.bucket_name)))
            .map(|bucket| format!("s3://{bucket}/moco/{namespace}/{name}")),
        endpoint: bucket.and_then(|b| filled(b.endpoint_url.as_ref())),
        secret: config
            .and_then(|c| c.env_from.as_ref())
            .and_then(|e| e.first())
            .and_then(|e| e.secret_ref.as_ref())
            .and_then(|r| filled(r.name.as_ref())),
        region: None,
        retention: None,
        in_use: named.is_some() && policy.is_some(),
    };
    let schedules = policy
        .and_then(|p| filled(Some(&p.spec.schedule)))
        .map(|cron| Schedule {
            name: format!("{namespace}/{wanted}"),
            provider: MODULE.id.to_owned(),
            cron,
            paused: named.is_none(),
            targets: vec![Target {
                kind: TargetKind::Database,
                name: name.to_owned(),
            }],
            note: None,
            ..Schedule::default()
        })
        .into_iter()
        .collect();
    let mut runs = databases::job_runs(MODULE.id, name, jobs, &[format!("moco-backup-{name}")]);
    let stored = runs.iter().any(Run::stored) || last_backup(cluster).is_some();
    newest(&mut runs, 20);
    // The newest backup's binary logs are not in the bucket yet, so it restores to the time of
    // its dump, not the time the Job finished.
    if let (Some(run), Some(time)) = (
        runs.iter_mut().find(|r| r.outcome == Outcome::Succeeded),
        last_backup(cluster),
    ) {
        run.restore_from = Some(time);
    }
    Backups {
        ready: store.in_use && state == State::Ready,
        endpoints: store
            .destination
            .is_some()
            .then(|| store.endpoint.clone())
            .into_iter()
            .collect(),
        store: Some(store),
        schedules,
        runs,
        stored,
        recovery_window: None,
        archive_failure: None,
    }
}

/// One `MySQLCluster` as a database, with its `BackupPolicy` and the newest twenty backup Jobs.
///
/// The objects are the cluster port's answers, which become typed here; the `MySQLCluster` also
/// stays as read for [`Database::object`], so an edit starts from every field the cluster has.
///
/// # Errors
///
/// When one of the objects does not read as its kind.
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    policies: &[DynamicObject],
    jobs: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let cluster: MySqlCluster = try_parsed(object)?;
    let name = cluster.metadata.name.clone().unwrap_or_default();
    // Only this cluster's own policy, so another cluster's unreadable one does not hide this one.
    let policies = policies
        .iter()
        .filter(|p| {
            let named = cluster.spec.backup_policy_name.as_deref() == p.metadata.name.as_deref();
            let made_for = p
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(DATABASE_LABEL))
                .is_some_and(|database| *database == name);
            named || made_for
        })
        .map(try_parsed)
        .collect::<Result<Vec<BackupPolicy>, _>>()?;
    let jobs = jobs
        .iter()
        .map(try_parsed)
        .collect::<Result<Vec<Job>, _>>()?;
    let members = cluster.spec.replicas.map_or(1, i64::from);
    let status = cluster.status.as_ref();
    let ready = status.and_then(|s| s.synced_replicas).unwrap_or(0);
    let (state, setup_problem) = with_setup(state(&cluster, members, ready), &name, &jobs);
    let healthy = condition(&cluster, "Healthy");
    let server = mysqld(&cluster);
    let image = server.and_then(|c| c.image.clone());
    let claim = data_claim(&cluster);
    let app = app_user(&cluster).unwrap_or_else(|| AppUser {
        username: WRITABLE.to_owned(),
        database: None,
        secret: format!("moco-{name}"),
        password_key: WRITABLE_KEY.to_owned(),
    });
    Ok(Database {
        origin: zeabur_model::Origin::complete(
            "moco.cybozu.com/v1beta2",
            "MySQLCluster",
            Some(namespace),
            &name,
        ),
        engine: Engine::Mysql,
        provider: MODULE.id.to_owned(),
        api_version: format!("{}/{}", CLUSTERS.group, CLUSTERS.version),
        api_group: CLUSTERS.group.to_owned(),
        api_group_version: CLUSTERS.version.to_owned(),
        kind: CLUSTERS.kind.to_owned(),
        resource: CLUSTERS.resource.to_owned(),
        state,
        phase: healthy.map(|c| c.reason.clone()),
        message: setup_problem.or_else(|| {
            healthy
                .filter(|c| c.status != MySqlClusterStatusConditionsStatus::True)
                .and_then(|c| filled(Some(&c.message)))
        }),
        members,
        ready,
        primary: status
            .filter(|s| s.conditions.is_some())
            .map(|s| format!("moco-{name}-{}", s.current_primary_index)),
        version: image.as_deref().and_then(databases::tag).map(str::to_owned),
        image,
        storage: claim
            .and_then(|c| c.spec.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .and_then(databases::quantity),
        storage_class: claim.and_then(|c| filled(c.spec.storage_class_name.as_ref())),
        claims: Vec::new(),
        resources: server
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| serde_json::to_value(r).ok()),
        connection: Connection {
            host: format!("moco-{name}-primary.{namespace}.svc"),
            port: 3306,
            database: app.database.clone(),
            username: Some(app.username.clone()),
            secret: app.secret.clone(),
            username_key: None,
            password_key: app.password_key.clone(),
            options: None,
        },
        app: Some(app),
        backups: backups_of(namespace, &cluster, &name, state, &policies, &jobs),
        created_at: cluster.metadata.creation_timestamp.as_ref().map(|t| t.0),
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

    fn database(
        namespace: &str,
        object: &DynamicObject,
        policies: &[DynamicObject],
        jobs: &[DynamicObject],
    ) -> Database {
        super::database(namespace, object, policies, jobs).unwrap()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn backup_status(time: &str) -> Value {
        serde_json::json!({
            "binlogFilename": "binlog.000001", "binlogSize": 0, "dumpSize": 0, "elapsed": "1s",
            "gtidSet": "", "workDirUsage": 0, "sourceIndex": 0, "sourceUUID": "u", "time": time, "warnings": []
        })
    }

    fn cluster(status: &Value) -> DynamicObject {
        let mut status = status.clone();
        if let Some(fields) = status.as_object_mut() {
            fields.entry("currentPrimaryIndex").or_insert(0.into());
        }
        object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
            "metadata": {"name": "mysql", "namespace": "shop",
                         "annotations": {"zeabur.com/restored-from": "old",
                                         "zeabur.com/restored-time": "2026-10-20T03:00:00Z"}},
            "spec": {
                "replicas": 3,
                "backupPolicyName": "mysql-backups",
                "podTemplate": {"spec": {"containers": [
                    {"name": "mysqld", "image": "ghcr.io/cybozu-go/moco/mysql:8.4.10",
                     "resources": {"limits": {"memory": "1Gi"}}}]}},
                "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"}, "spec": {
                    "storageClassName": "local-path",
                    "resources": {"requests": {"storage": "5Gi"}}}}]
            },
            "status": status
        }))
    }

    #[test]
    fn a_healthy_cluster_with_its_policy_and_backup_jobs() {
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "mysql-backups", "namespace": "shop"},
            "spec": {"schedule": "0 3 * * *", "jobConfig": {
                "serviceAccountName": "mysql-backup", "workVolume": {"emptyDir": {}},
                "envFrom": [{"secretRef": {"name": "mysql-backups-s3"}}],
                "bucketConfig": {"bucketName": "b", "endpointURL": "https://s3.example.com"}}}
        }));
        let job = |name: &str, owner: &str, status: Value| {
            object(serde_json::json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": name, "namespace": "shop", "ownerReferences": [
                    {"apiVersion": "batch/v1", "kind": "CronJob", "name": owner, "uid": "u",
                     "controller": true}]},
                "status": status
            }))
        };
        let jobs = [
            job(
                "moco-backup-mysql-1",
                "moco-backup-mysql",
                serde_json::json!({
                "startTime": "2026-10-20T03:00:00Z", "completionTime": "2026-10-20T03:02:00Z"}),
            ),
            job(
                "moco-backup-mysql-2",
                "moco-backup-mysql",
                serde_json::json!({
                "startTime": "2026-10-21T03:00:00Z", "completionTime": "2026-10-21T03:02:00Z"}),
            ),
            job(
                "moco-backup-mysql-3",
                "moco-backup-mysql",
                serde_json::json!({
                "startTime": "2026-10-22T03:00:00Z",
                "conditions": [{"type": "Failed", "status": "True", "message": "BackoffLimitExceeded"}]}),
            ),
            job("other", "moco-backup-other", serde_json::json!({})),
        ];
        let db = database(
            "shop",
            &cluster(&serde_json::json!({
                "conditions": [{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                               {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                               {"type": "Healthy", "status": "True", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
                "currentPrimaryIndex": 1, "syncedReplicas": 3,
                "backup": backup_status("2026-10-21T03:00:05Z")
            })),
            &[policy],
            &jobs,
        );
        assert_eq!(db.state, State::Ready);
        assert_eq!(db.primary.as_deref(), Some("moco-mysql-1"));
        assert_eq!(db.version.as_deref(), Some("8.4.10"));
        assert_eq!(db.connection.host, "moco-mysql-primary.shop.svc");
        assert_eq!(db.app.as_ref().and_then(|a| a.database.as_deref()), None);
        let store = db.backups.store.unwrap();
        assert_eq!(store.destination.as_deref(), Some("s3://b/moco/shop/mysql"));
        assert_eq!(store.secret.as_deref(), Some("mysql-backups-s3"));
        assert_eq!(db.backups.schedules[0].cron, "0 3 * * *");
        let runs: Vec<_> = db
            .backups
            .runs
            .iter()
            .map(|r| (r.name.as_str(), r.outcome, r.restore_from.as_deref()))
            .collect();
        assert_eq!(
            runs,
            [
                ("moco-backup-mysql-3", Outcome::Failed, None),
                (
                    "moco-backup-mysql-2",
                    Outcome::Succeeded,
                    Some("2026-10-21T03:00:05Z")
                ),
                (
                    "moco-backup-mysql-1",
                    Outcome::Succeeded,
                    Some("2026-10-20T03:02:00Z")
                ),
            ]
        );
        assert_eq!(db.restored.map(|r| r.from), Some("old".to_owned()));
    }

    #[test]
    fn conditions_decide_the_state() {
        let with = |conditions: Value| {
            database(
                "shop",
                &cluster(&serde_json::json!({"conditions": conditions, "syncedReplicas": 2})),
                &[],
                &[],
            )
            .state
        };
        assert_eq!(with(serde_json::json!([])), State::Progressing);
        assert_eq!(
            with(
                serde_json::json!([{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                    {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                    {"type": "Healthy", "status": "False", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}])
            ),
            State::Degraded
        );
        assert_eq!(
            with(
                serde_json::json!([{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                    {"type": "Available", "status": "False", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}])
            ),
            State::Failed
        );
        let mut changed = cluster(&serde_json::json!({
            "conditions": [{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Healthy", "status": "True", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
            "syncedReplicas": 3,
            "reconcileInfo": {"generation": 1}
        }));
        changed.metadata.generation = Some(2);
        assert_eq!(
            database("shop", &changed, &[], &[]).state,
            State::Progressing
        );
    }

    #[test]
    fn the_app_database_waits_for_its_setup_job() {
        let mut annotated = cluster(&serde_json::json!({
            "conditions": [{"type": "Initialized", "status": "True", "reason": "Initialized", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Available", "status": "True", "reason": "Available", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                           {"type": "Healthy", "status": "True", "reason": "Healthy", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
            "syncedReplicas": 3
        }));
        annotated.metadata.annotations = Some(
            [(APP_DATABASE, "app"), (APP_SECRET, "mysql-app")]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        );
        let setup = |conditions: Value| {
            object(serde_json::json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "mysql-app-setup", "namespace": "shop"},
                "status": {"conditions": conditions}
            }))
        };
        let with = |conditions: Value| database("shop", &annotated, &[], &[setup(conditions)]);
        assert_eq!(with(serde_json::json!([])).state, State::Progressing);
        let failed = with(serde_json::json!([{"type": "Failed", "status": "True"}]));
        assert_eq!(failed.state, State::Failed);
        assert!(failed.message.unwrap().contains("mysql-app-setup"));
        let done = with(serde_json::json!([{"type": "Complete", "status": "True"}]));
        assert_eq!(done.state, State::Ready);
        assert_eq!(done.connection.username.as_deref(), Some("app"));
        assert_eq!(done.connection.database.as_deref(), Some("app"));
        assert_eq!(done.connection.secret, "mysql-app");
        assert_eq!(done.connection.password_key, "password");
    }

    #[test]
    fn a_kept_policy_the_cluster_no_longer_names_is_paused() {
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "mysql-backups", "namespace": "shop",
                         "labels": {"zeabur.com/database": "mysql"}},
            "spec": {"schedule": "0 3 * * *", "jobConfig": {
                "serviceAccountName": "mysql-backup", "workVolume": {"emptyDir": {}},
                "envFrom": [{"secretRef": {"name": "mysql-backups-s3"}}],
                "bucketConfig": {"bucketName": "b"}}}
        }));
        let mut off = cluster(&serde_json::json!({}));
        if let Some(spec) = off.data.pointer_mut("/spec").and_then(Value::as_object_mut) {
            spec.remove("backupPolicyName");
        }
        let backups = database("shop", &off, &[policy], &[]).backups;
        let store = backups.store.unwrap();
        assert_eq!(store.name, "mysql-backups");
        assert_eq!(store.secret.as_deref(), Some("mysql-backups-s3"));
        assert!(!store.in_use);
        assert!(backups.schedules[0].paused);
    }

    #[test]
    fn the_last_backup_time_says_the_bucket_holds_a_backup_after_its_jobs_are_gone() {
        let backed_up =
            cluster(&serde_json::json!({"backup": backup_status("2026-09-01T03:00:00Z")}));
        assert!(database("shop", &backed_up, &[], &[]).backups.stored);
        let never = cluster(&serde_json::json!({}));
        assert!(!database("shop", &never, &[], &[]).backups.stored);
    }

    #[test]
    fn a_cluster_that_does_not_match_its_definition_is_not_readable() {
        let mut broken = cluster(&serde_json::json!({}));
        broken.data["spec"]
            .as_object_mut()
            .unwrap()
            .remove("podTemplate");
        let error = super::database("shop", &broken, &[], &[]).unwrap_err();
        assert_eq!(
            (error.kind.as_str(), error.name.as_str()),
            ("MySQLCluster", "mysql")
        );
        assert!(error.error.contains("podTemplate"), "{error}");
    }

    #[test]
    fn another_clusters_unreadable_policy_does_not_hide_this_one() {
        let other = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "theirs", "namespace": "shop",
                         "labels": {"zeabur.com/database": "other"}},
            "spec": {}
        }));
        let db = super::database("shop", &cluster(&serde_json::json!({})), &[other], &[]);
        assert!(db.is_ok());
    }
}
