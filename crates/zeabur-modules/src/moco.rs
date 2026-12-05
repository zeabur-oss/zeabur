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
//! [moco-usage]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md
//! [moco-crd]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/crd_mysqlcluster_v1beta2.md
//! [moco-backup]: https://github.com/cybozu-go/moco/blob/v0.37.0/docs/backup.md
//! [moco-types]: https://github.com/cybozu-go/moco/blob/v0.37.0/api/v1beta2/mysqlcluster_types.go
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

mod view;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::DynamicObject;
use zeabur_model::ViewGap;
use zeabur_model::kernel::names::LABEL_DATABASE as DATABASE_LABEL;
use zeabur_model::readiness::{self, Condition, GenericStatus, Status};

use self::view::{ClaimTemplate, Cluster, Container, Policy, StatusCondition};
use crate::backups::{Outcome, Run, Schedule, Target, TargetKind, newest};
use crate::databases::{self, AppUser, Backups, Connection, Database, Engine, State, Store};
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled};

/// The `apiVersion` the views read, named in a gap.
const VERSION: &str = "moco.cybozu.com/v1beta2";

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

/// What a `MySQLCluster` or a `BackupPolicy` says that Zeabur could not read, by what it would
/// have decided.
#[derive(Default)]
struct Gaps {
    /// `spec.offline`, `spec.replicas` and the status: without them the state is not known.
    state: Vec<ViewGap>,
    /// Shown values: the image, the resources, the storage and the primary.
    shown: Vec<ViewGap>,
    /// The backup policy and the last backup: without them what backups can do is not known.
    backups: Vec<ViewGap>,
}

/// What Zeabur concludes from a `MySQLCluster`, each field read or named as a gap.
struct Facts<'a> {
    offline: bool,
    replicas: Option<i64>,
    policy_name: Option<String>,
    mysqld: Option<&'a Container>,
    data_claim: Option<&'a ClaimTemplate>,
    conditions: &'a [StatusCondition],
    has_conditions: bool,
    generation: Option<i64>,
    synced: i64,
    primary_index: Option<i64>,
    last_backup: Option<String>,
}

fn facts<'a>(view: &'a Cluster, spec: &'a view::ClusterSpec, gaps: &mut Gaps) -> Facts<'a> {
    if view.spec.is_none() {
        for own in [&mut gaps.state, &mut gaps.shown, &mut gaps.backups] {
            own.push(ViewGap::unset("spec", VERSION));
        }
    }
    let containers = spec
        .pod_template
        .get("spec.podTemplate", VERSION, &mut gaps.shown)
        .and_then(|t| t.spec.as_ref())
        .and_then(|s| s.containers.as_deref())
        .unwrap_or_default();
    let status = view.status.as_ref();
    let conditions = status.and_then(|s| {
        s.conditions
            .get("status.conditions", VERSION, &mut gaps.state)
    });
    Facts {
        offline: spec.offline.get("spec.offline", VERSION, &mut gaps.state) == Some(&true),
        replicas: spec
            .replicas
            .get("spec.replicas", VERSION, &mut gaps.state)
            .copied(),
        policy_name: spec
            .backup_policy_name
            .get("spec.backupPolicyName", VERSION, &mut gaps.backups)
            .and_then(|n| filled(Some(n))),
        mysqld: containers
            .iter()
            .find(|c| c.name.as_deref() == Some("mysqld")),
        data_claim: spec
            .volume_claim_templates
            .get("spec.volumeClaimTemplates", VERSION, &mut gaps.shown)
            .into_iter()
            .flatten()
            .find(|c| c.metadata.as_ref().and_then(|m| m.name.as_deref()) == Some("mysql-data")),
        conditions: conditions.map_or(&[], Vec::as_slice),
        has_conditions: conditions.is_some(),
        generation: status
            .and_then(|s| {
                s.reconcile_info
                    .get("status.reconcileInfo", VERSION, &mut gaps.state)
            })
            .and_then(|r| r.generation),
        synced: status
            .and_then(|s| {
                s.synced_replicas
                    .get("status.syncedReplicas", VERSION, &mut gaps.state)
            })
            .copied()
            .unwrap_or(0),
        primary_index: status
            .and_then(|s| {
                s.current_primary_index
                    .get("status.currentPrimaryIndex", VERSION, &mut gaps.shown)
            })
            .copied(),
        last_backup: status
            .and_then(|s| s.backup.get("status.backup", VERSION, &mut gaps.backups))
            .and_then(|b| filled(b.time.as_ref())),
    }
}

/// A condition of the `MySQLCluster`, by its type.
fn condition<'a>(facts: &Facts<'a>, kind: &str) -> Option<&'a StatusCondition> {
    facts
        .conditions
        .iter()
        .find(|c| c.r#type.as_deref() == Some(kind))
}

/// The state of a `MySQLCluster`: paused while `spec.offline` holds, else the kstatus generic
/// rule with `status.reconcileInfo.generation` as the observed generation, then its conditions.
fn state(meta: &ObjectMeta, facts: &Facts<'_>, members: i64) -> State {
    if facts.offline {
        return State::Paused;
    }
    let status = GenericStatus {
        observed_generation: facts.generation,
        conditions: facts
            .conditions
            .iter()
            .map(|c| Condition {
                type_: c.r#type.clone().unwrap_or_default(),
                status: c.status.clone().unwrap_or_default(),
                reason: c.reason.clone(),
                message: c.message.clone(),
            })
            .collect(),
    };
    let holds = |kind: &str| {
        status
            .conditions
            .iter()
            .any(|c| c.type_ == kind && c.status == "True")
    };
    match readiness::generic(meta, &status).readiness.status {
        Status::InProgress => State::Progressing,
        Status::Current if holds("Healthy") => databases::by_members(members, facts.synced),
        Status::Current if holds("Available") => State::Degraded,
        Status::Current if !holds("Initialized") => State::Progressing,
        Status::Current | Status::Failed => State::Failed,
    }
}

/// The annotation naming the app database and its user.
pub const APP_DATABASE: &str = "zeabur.com/app-database";
/// The annotation naming the Secret that holds the app user's password, key `password`.
pub const APP_SECRET: &str = "zeabur.com/app-secret";

fn app_user(meta: &ObjectMeta) -> Option<AppUser> {
    let annotations = meta.annotations.as_ref()?;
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

/// A `BackupPolicy`, read.
struct PolicyRead {
    name: Option<String>,
    labels_database: Option<String>,
    schedule: Option<String>,
    bucket: Option<String>,
    endpoint: Option<String>,
    secret: Option<String>,
    /// The fields that do not read, of this policy.
    gaps: Vec<ViewGap>,
}

/// `object` as a policy. One that is not the shape of its kind reads as a gap at `spec`, so only
/// the backups of the cluster that names it are unknown.
fn read_policy(object: &DynamicObject) -> PolicyRead {
    let name = object.metadata.name.clone();
    let labels_database = object
        .metadata
        .labels
        .as_ref()
        .and_then(|l| l.get(DATABASE_LABEL))
        .cloned();
    let view: Policy = match read(object, VERSION) {
        Ok(view) => view,
        Err(error) => {
            return PolicyRead {
                gaps: vec![
                    ViewGap::unread("spec", VERSION, &error.error)
                        .of(name.as_deref().unwrap_or_default()),
                ],
                name,
                labels_database,
                schedule: None,
                bucket: None,
                endpoint: None,
                secret: None,
            };
        }
    };
    let mut gaps = Vec::new();
    if view.spec.is_none() {
        gaps.push(ViewGap::unset("spec", VERSION));
    }
    let policy_spec = view.spec.unwrap_or_default();
    let schedule = policy_spec
        .schedule
        .get("spec.schedule", VERSION, &mut gaps)
        .and_then(|s| filled(Some(s)));
    let config = policy_spec
        .job_config
        .get("spec.jobConfig", VERSION, &mut gaps);
    let bucket = config.and_then(|c| c.bucket_config.as_ref());
    let policy = name.clone().unwrap_or_default();
    PolicyRead {
        name,
        labels_database,
        schedule,
        bucket: bucket.and_then(|b| filled(b.bucket_name.as_ref())),
        endpoint: bucket.and_then(|b| filled(b.endpoint_url.as_ref())),
        secret: config
            .and_then(|c| c.env_from.as_ref())
            .and_then(|e| e.first())
            .and_then(|e| e.secret_ref.as_ref())
            .and_then(|r| filled(r.name.as_ref())),
        gaps: gaps.into_iter().map(|gap| gap.of(&policy)).collect(),
    }
}

fn backups_of(
    namespace: &str,
    facts: &Facts<'_>,
    name: &str,
    state: State,
    policies: &[PolicyRead],
    jobs: &[Job],
    unread: Vec<ViewGap>,
) -> Backups {
    // A policy Zeabur made stays when backups are turned off, and the cluster no longer names it.
    let named = facts.policy_name.clone();
    let made_for = |p: &PolicyRead| p.labels_database.as_deref() == Some(name);
    let policy = policies.iter().find(|p| {
        named
            .as_ref()
            .map_or_else(|| made_for(p), |wanted| p.name.as_ref() == Some(wanted))
    });
    let Some(wanted) = named
        .clone()
        .or_else(|| policy.and_then(|p| p.name.clone()))
    else {
        // A backup taken before the policy went is still in its bucket.
        return Backups {
            stored: facts.last_backup.is_some(),
            unread,
            ..Backups::default()
        };
    };
    let store = Store {
        name: wanted.clone(),
        destination: policy
            .and_then(|p| p.bucket.as_ref())
            .map(|bucket| format!("s3://{bucket}/moco/{namespace}/{name}")),
        endpoint: policy.and_then(|p| p.endpoint.clone()),
        secret: policy.and_then(|p| p.secret.clone()),
        region: None,
        retention: None,
        in_use: named.is_some() && policy.is_some(),
    };
    let target = Target {
        kind: TargetKind::Database,
        name: name.to_owned(),
        engine: Some(Engine::Mysql),
    };
    let schedules = policy
        .and_then(|p| p.schedule.clone())
        .map(|cron| Schedule {
            name: format!("{namespace}/{wanted}"),
            provider: MODULE.id.to_owned(),
            cron,
            paused: named.is_none(),
            targets: vec![target.clone()],
            note: None,
            ..Schedule::default()
        })
        .into_iter()
        .collect();
    let mut runs = databases::job_runs(MODULE.id, &target, jobs, &[format!("moco-backup-{name}")]);
    let stored = runs.iter().any(Run::stored) || facts.last_backup.is_some();
    newest(&mut runs, 20);
    // The newest backup's binary logs are not in the bucket yet, so it restores to the time of
    // its dump, not the time the Job finished.
    if let (Some(run), Some(time)) = (
        runs.iter_mut().find(|r| r.outcome == Outcome::Succeeded),
        facts.last_backup.clone(),
    ) {
        run.restore_from = Some(time);
    }
    Backups {
        ready: unread.is_empty() && store.in_use && state == State::Ready,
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
        unread,
    }
}

/// One `MySQLCluster` as a database, with its `BackupPolicy` and the newest twenty backup Jobs.
///
/// The objects are the cluster port's answers, which are read through views of the fields
/// Zeabur uses; the `MySQLCluster` also stays as read for [`Database::object`], so an edit
/// starts from every field the cluster has.
///
/// A field that does not read leaves out only what needs it: without `spec.replicas`, the
/// conditions or `status.syncedReplicas` the state is unknown, without the backup policy what
/// backups can do is. `Database::unread` and `Backups::unread` say which field.
///
/// # Errors
///
/// When the cluster or one of its backup Jobs is not the shape of its kind at all.
#[expect(
    clippy::too_many_lines,
    reason = "one object's fields, read top to bottom"
)]
pub fn database(
    namespace: &str,
    object: &DynamicObject,
    policies: &[DynamicObject],
    jobs: &[DynamicObject],
) -> Result<Database, NotReadable> {
    let view: Cluster = read(object, VERSION)?;
    let mut gaps = Gaps::default();
    let default = view::ClusterSpec::default();
    let facts = facts(&view, view.spec.as_ref().unwrap_or(&default), &mut gaps);
    let name = object.metadata.name.clone().unwrap_or_default();
    // Only this cluster's own policy, so another cluster's unreadable one does not hide this one.
    let policies = policies
        .iter()
        .filter(|p| {
            let named = facts.policy_name.as_deref() == p.metadata.name.as_deref();
            let made_for = p
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(DATABASE_LABEL))
                .is_some_and(|database| *database == name);
            named || made_for
        })
        .map(read_policy)
        .collect::<Vec<_>>();
    let jobs = jobs
        .iter()
        .map(crate::try_parsed)
        .collect::<Result<Vec<Job>, _>>()?;
    gaps.backups
        .extend(policies.iter().flat_map(|p| p.gaps.iter().cloned()));
    let members = facts.replicas.unwrap_or(1);
    let ready = facts.synced;
    let state = if gaps.state.is_empty() {
        state(&object.metadata, &facts, members)
    } else {
        State::Unknown
    };
    let (state, setup_problem) = with_setup(state, &name, &jobs);
    let healthy = condition(&facts, "Healthy");
    let image = facts.mysqld.and_then(|c| c.image.clone());
    let claim = facts.data_claim.and_then(|c| c.spec.as_ref());
    let app = app_user(&object.metadata).unwrap_or_else(|| AppUser {
        username: WRITABLE.to_owned(),
        database: None,
        secret: format!("moco-{name}"),
        password_key: WRITABLE_KEY.to_owned(),
    });
    Ok(Database {
        group: None,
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
        phase: healthy.and_then(|c| c.reason.clone()),
        message: setup_problem.or_else(|| {
            healthy
                .filter(|c| c.status.as_deref() != Some("True"))
                .and_then(|c| filled(c.message.as_ref()))
        }),
        members,
        ready,
        primary: facts
            .has_conditions
            .then_some(facts.primary_index)
            .flatten()
            .map(|index| format!("moco-{name}-{index}")),
        version: image.as_deref().and_then(databases::tag).map(str::to_owned),
        image,
        storage: claim
            .and_then(|c| c.resources.as_ref())
            .and_then(|r| r.requests.as_ref())
            .and_then(|r| r.get("storage"))
            .and_then(databases::quantity),
        storage_class: claim.and_then(|c| filled(c.storage_class_name.as_ref())),
        claims: Vec::new(),
        resources: facts.mysqld.and_then(|c| c.resources.clone()),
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
        backups: backups_of(
            namespace,
            &facts,
            &name,
            state,
            &policies,
            &jobs,
            unique(&gaps.backups),
        ),
        created_at: object.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: databases::written(object),
        pods: Vec::new(),
        restored: databases::restored(object),
        unmanaged: false,
        unread: unique(&[gaps.state, gaps.shown].concat()),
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
    fn a_field_of_another_shape_still_lists_the_cluster_and_leaves_out_what_needs_it() {
        let mut broken = cluster(&serde_json::json!({}));
        broken.data["spec"]["replicas"] = serde_json::json!("three");
        let db = database("shop", &broken, &[], &[]);
        assert_eq!(db.name, "mysql");
        assert_eq!(db.unreadable, None);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.version.as_deref(), Some("8.4.10"));
        assert_eq!(db.connection.port, 3306);
        assert_eq!(db.unread.len(), 1);
        assert_eq!(db.unread[0].path, "spec.replicas");
        assert_eq!(db.unread[0].version, "moco.cybozu.com/v1beta2");
        assert_eq!(db.backups.unread, Vec::<ViewGap>::new());
    }

    #[test]
    fn a_cluster_without_a_spec_is_unknown_not_empty() {
        let mut bare = cluster(&serde_json::json!({}));
        bare.data["spec"] = Value::Null;
        let db = database("shop", &bare, &[], &[]);
        assert_eq!(db.state, State::Unknown);
        assert_eq!(db.unread, [ViewGap::unset("spec", VERSION)]);
        assert_eq!(db.backups.unread, [ViewGap::unset("spec", VERSION)]);
        assert!(!db.backups.ready);
        let mut none = cluster(&serde_json::json!({}));
        none.data.as_object_mut().unwrap().remove("spec");
        assert_eq!(database("shop", &none, &[], &[]).state, State::Unknown);
    }

    #[test]
    fn a_policy_that_is_not_a_map_leaves_out_only_the_backups() {
        let mut named = cluster(&serde_json::json!({}));
        named.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "daily", "namespace": "shop"},
            "spec": "daily"
        }));
        let plain = database("shop", &named, &[], &[]);
        let db = database("shop", &named, &[policy], &[]);
        assert_eq!(db.unreadable, None);
        assert_eq!(db.state, plain.state);
        assert_eq!(db.connection.host, plain.connection.host);
        assert_eq!(db.unread, plain.unread);
        assert!(!db.backups.ready);
        let gap = &db.backups.unread[0];
        assert_eq!(gap.path, "spec");
        assert_eq!(gap.object.as_deref(), Some("daily"));
        assert!(matches!(
            gap.reason,
            zeabur_model::ViewGapReason::Unread { .. }
        ));
    }

    #[test]
    fn a_policy_without_a_spec_leaves_out_the_backups() {
        let mut named = cluster(&serde_json::json!({}));
        named.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "daily", "namespace": "shop"}
        }));
        let db = database("shop", &named, &[policy], &[]);
        assert_eq!(db.backups.unread.len(), 1);
        assert_eq!(db.backups.unread[0].path, "spec");
        assert_eq!(db.backups.unread[0].object.as_deref(), Some("daily"));
    }

    #[test]
    fn a_policy_field_of_another_shape_leaves_out_only_the_backups() {
        let mut broken = cluster(&serde_json::json!({}));
        broken.data["spec"]["backupPolicyName"] = serde_json::json!("daily");
        let policy = object(serde_json::json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
            "metadata": {"name": "daily", "namespace": "shop"},
            "spec": {"schedule": 7}
        }));
        let db = database("shop", &broken, &[policy], &[]);
        assert_eq!(db.unread, Vec::<ViewGap>::new());
        assert!(!db.backups.ready);
        assert_eq!(db.backups.unread.len(), 1);
        assert_eq!(db.backups.unread[0].object.as_deref(), Some("daily"));
        assert_eq!(db.backups.unread[0].path, "spec.schedule");
    }

    #[test]
    fn a_newer_moco_with_extra_fields_and_a_new_condition_status_still_reads() {
        let mut newer = cluster(&serde_json::json!({
            "conditions": [{"type": "Initialized", "status": "Maybe", "reason": "R",
                            "message": "", "observedGeneration": 4, "futureField": 1}],
            "syncedReplicas": 1, "futureStatus": {"a": 1}
        }));
        newer.data["spec"]["futureSpec"] = serde_json::json!({"a": 1});
        newer.data["spec"]["podTemplate"]["spec"]["containers"][0]["futureContainer"] =
            serde_json::json!(true);
        let db = database("shop", &newer, &[], &[]);
        assert_eq!(db.version.as_deref(), Some("8.4.10"));
        // A status Zeabur does not know is not "True".
        assert_eq!(db.state, State::Progressing);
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
