//! What a plan does once applied, beyond the fields it writes: which workloads roll and whether
//! that leaves a moment with no pod, what data goes, and which fields it removes.
//!
//! The preview does not predict whether new pods fit. After apply, the rollout shows its progress
//! and the reason a pod cannot start.
//!
//! # Rollouts
//!
//! A change to a workload's pod template replaces its pods; a change to `replicas` adds or removes
//! some. How pods are replaced is the workload's strategy [k8s-deployment-strategy]
//! [k8s-statefulset-updates] [k8s-daemonset-updates]:
//!
//! - a Deployment's `Recreate` stops every pod before starting new ones: a moment with none;
//! - a Deployment's `RollingUpdate` keeps `replicas - maxUnavailable` pods (`maxSurge` rounded up
//!   and `maxUnavailable` down) and adds up to `maxSurge` new ones first; with no surge and every
//!   pod allowed to be unavailable, there is a moment with none;
//! - a StatefulSet replaces one pod at a time, stopping it first: with one replica, a moment with
//!   none. With `OnDelete` the pods change only when they are deleted;
//! - a DaemonSet replaces the pod of each node, stopping it first unless `maxSurge` is set.
//!
//! The workload after the write is the answer to the plan's dry run, so its strategy, replicas and
//! their numbers are those kube-apiserver fills in when the object leaves them out.
//!
//! A ConfigMap or Secret change reaches containers that read it into variables only when they
//! restart (the plan's `restartNeeded` warning); those workloads are listed as `pendingRestart`.
//!
//! # Data
//!
//! A deleted claim's data may go with it (the plan's `claimDataMayBeLost` warning names the reclaim
//! policy). A pod's `emptyDir` volumes live only as long as the pod [k8s-emptydir], so a workload
//! that rolls or is deleted loses them. A StatefulSet whose `persistentVolumeClaimRetentionPolicy`
//! says `Delete` takes its claims with it when it is deleted or scaled down
//! [k8s-statefulset-pvc-retention].
//!
//! # Removed fields
//!
//! Every field a plan removes is listed, with whether it was left out of an edited YAML (an edit
//! replaces the object, so what it leaves out goes) or asked for. A form's change removes only
//! what it names.
//!
//! [k8s-deployment-strategy]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#strategy
//! [k8s-statefulset-updates]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#update-strategies
//! [k8s-daemonset-updates]: https://kubernetes.io/docs/tasks/manage-daemon/update-daemon-set/
//! [k8s-emptydir]: https://kubernetes.io/docs/concepts/storage/volumes/#emptydir
//! [k8s-statefulset-pvc-retention]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#persistentvolumeclaim-retention

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
#[expect(
    clippy::disallowed_types,
    reason = "a plan reads the objects of the project of any kind"
)]
use zeabur_kube::DynamicObject;
use zeabur_kube::k8s_openapi::api::apps::v1::{
    DaemonSetUpdateStrategy, DeploymentStrategy, StatefulSetPersistentVolumeClaimRetentionPolicy,
    StatefulSetUpdateStrategy,
};
use zeabur_kube::k8s_openapi::api::core::v1::{Container, PersistentVolumeClaim, Volume};
use zeabur_kube::k8s_openapi::api::networking::v1::IngressRule;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_model::{WorkloadKind, WorkloadRef};
use zeabur_modules::databases::{DatabaseProvider, Engine, Objects};
use zeabur_plan::json::{ReadError, list_at, read_at};
use zeabur_plan::{
    Change, CommandUnprovenReason, ObjectName, Plan, PlanRequest, PlannedObject, Warning, Write,
};

use super::{ProjectObjects, ReadObjects};
use crate::error::ApiError;

/// What happens to a workload's pods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RolloutAction {
    /// Its pods are replaced: the pod template changes.
    Roll,
    /// Pods are added or removed: `replicas` changes.
    Scale,
    /// It is created: its pods start.
    Start,
    /// It is deleted: its pods stop.
    Stop,
    /// It reads a changed ConfigMap or Secret into variables and is not restarted: the running
    /// pods keep the old values until they restart.
    PendingRestart,
}

/// One workload whose pods a plan changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rollout {
    /// The workload.
    pub workload: WorkloadRef,
    /// What happens to its pods.
    pub actions: Vec<RolloutAction>,
    /// Replicas before, for a scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_replicas: Option<i32>,
    /// Replicas after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i32>,
    /// `RollingUpdate`, `Recreate` or `OnDelete`, for a roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    /// Its strategy allows a moment with no pod serving (on a node, for a DaemonSet).
    pub downtime: bool,
    /// The container that serves has a readiness probe, for a roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness_probe: Option<bool>,
    /// The pod template fields that change, at most ten.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

/// What kind of data a plan loses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DataLossKind {
    /// A deleted PersistentVolumeClaim; its volume follows its reclaim policy.
    ClaimDeleted,
    /// An `emptyDir` volume of pods that are replaced or stop.
    EmptyDir,
    /// A database's data directory that no volume holds, in containers that are replaced or stop.
    Container,
    /// Claims a StatefulSet deletes with itself or its removed replicas
    /// (`persistentVolumeClaimRetentionPolicy`).
    ClaimsOfStatefulSet,
}

/// Data a plan loses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DataLoss {
    /// What kind.
    pub kind: DataLossKind,
    /// The workload whose pods hold it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workload: Option<WorkloadRef>,
    /// The claim, or the StatefulSet's claim template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<String>,
    /// The volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    /// Where the containers mount it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mount_paths: Vec<String>,
}

/// A field the plan removes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Removal {
    /// The object.
    pub target: ObjectName,
    /// The field.
    pub path: String,
    /// Its value now (redacted for a Secret).
    pub before: String,
    /// It was left out of an edited YAML, rather than asked to be removed.
    pub left_out_of_edit: bool,
}

/// A database object a plan creates: its operator starts its members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseStart {
    /// The object's name.
    pub name: String,
    /// The engine.
    pub engine: Engine,
    /// The members it asks for.
    pub instances: i32,
}

/// What a plan does once applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// The workloads whose pods change, sorted.
    pub rollouts: Vec<Rollout>,
    /// The databases it creates, by name.
    pub databases: Vec<DatabaseStart>,
    /// The names of the databases it deletes.
    pub deleted_databases: Vec<String>,
    /// The public domains its new Ingresses and `HTTPRoutes` route, sorted.
    pub domains: Vec<String>,
    /// The data it loses.
    pub data_loss: Vec<DataLoss>,
    /// The fields it removes, by object then path.
    pub removals: Vec<Removal>,
}

impl Preview {
    /// The workloads whose roll interrupts them.
    pub(crate) fn interrupted(&self) -> Vec<&WorkloadRef> {
        self.rollouts
            .iter()
            .filter(|r| r.downtime)
            .map(|r| &r.workload)
            .collect()
    }
}

/// The workload a planned object is, when it is one.
pub(super) fn workload_of(object: &PlannedObject) -> Option<WorkloadRef> {
    let kind = WorkloadKind::parse(&object.target.kind)?;
    matches!(
        kind,
        WorkloadKind::Deployment | WorkloadKind::StatefulSet | WorkloadKind::DaemonSet
    )
    .then(|| WorkloadRef {
        kind,
        name: object.target.name.clone(),
    })
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn replicas(object: Option<&Value>) -> Result<Option<i32>, ReadError> {
    object.map_or(Ok(None), |object| read_at(object, "/spec/replicas"))
}

/// A count or a percentage of `replicas`, rounded up or down, as Kubernetes resolves `maxSurge`
/// and `maxUnavailable`; 0 when the workload has none.
fn resolve(value: Option<&IntOrString>, replicas: i32, up: bool) -> i32 {
    let text = match value {
        None => return 0,
        Some(IntOrString::Int(count)) => return *count,
        Some(IntOrString::String(text)) => text,
    };
    text.strip_suffix('%').map_or_else(
        || text.parse().unwrap_or(0),
        |percent| {
            let percent: i64 = percent.parse().unwrap_or(0);
            let scaled = i64::from(replicas) * percent;
            let resolved = if up {
                scaled.div_euclid(100) + i64::from(scaled.rem_euclid(100) != 0)
            } else {
                scaled.div_euclid(100)
            };
            i32::try_from(resolved).unwrap_or(i32::MAX)
        },
    )
}

/// The strategy of `object`, and whether it allows a moment in which no pod is available: every
/// replica may be unavailable at once, however many more it may start.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
pub(crate) fn strategy(
    kind: WorkloadKind,
    object: &Value,
) -> Result<(Option<String>, bool), ReadError> {
    let replicas = replicas(Some(object))?.unwrap_or_default();
    Ok(match kind {
        WorkloadKind::Deployment => {
            let strategy: DeploymentStrategy =
                read_at(object, "/spec/strategy")?.unwrap_or_default();
            if strategy.type_.as_deref() == Some("Recreate") {
                return Ok((strategy.type_, replicas > 0));
            }
            let rolling = strategy.rolling_update.unwrap_or_default();
            let surge = resolve(rolling.max_surge.as_ref(), replicas, true);
            let unavailable = resolve(rolling.max_unavailable.as_ref(), replicas, false);
            // Where both round to 0, the controller takes one pod down to go on.
            let unavailable = if surge == 0 {
                unavailable.max(1)
            } else {
                unavailable
            };
            (strategy.type_, replicas > 0 && unavailable >= replicas)
        }
        WorkloadKind::StatefulSet => {
            let strategy: StatefulSetUpdateStrategy =
                read_at(object, "/spec/updateStrategy")?.unwrap_or_default();
            let rolling = strategy.rolling_update.unwrap_or_default();
            // One at a time unless it says otherwise.
            let unavailable = resolve(rolling.max_unavailable.as_ref(), replicas, true).max(1);
            let down = strategy.type_.as_deref() != Some("OnDelete")
                && replicas > 0
                && unavailable >= replicas;
            (strategy.type_, down)
        }
        WorkloadKind::DaemonSet => {
            let strategy: DaemonSetUpdateStrategy =
                read_at(object, "/spec/updateStrategy")?.unwrap_or_default();
            let surge = resolve(
                strategy
                    .rolling_update
                    .as_ref()
                    .and_then(|r| r.max_surge.as_ref()),
                1,
                true,
            );
            let down = strategy.type_.as_deref() != Some("OnDelete") && surge == 0;
            (strategy.type_, down)
        }
        WorkloadKind::Job | WorkloadKind::CronJob => (None, false),
    })
}

/// Whether `container` of a workload has a readiness probe. Without a name, it is the container
/// that serves: the first with a port, or the first when none declares one.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn has_readiness(object: &Value, container: Option<&str>) -> Result<bool, ReadError> {
    let containers = list_at::<Container>(object, "/spec/template/spec/containers")?;
    let serving = || {
        containers
            .iter()
            .find(|c| c.ports.as_ref().is_some_and(|ports| !ports.is_empty()))
            .or_else(|| containers.first())
    };
    let found = container.map_or_else(serving, |name| containers.iter().find(|c| c.name == name));
    Ok(found.is_some_and(|c| c.readiness_probe.is_some()))
}

/// The services that a changed command can take down: their old pods stop before the new ones
/// run, or do not wait until the new ones work.
pub(super) fn unproven_commands(
    changes: &[Change],
    plan: &Plan,
    preview: &Preview,
) -> Result<Vec<Warning>, ReadError> {
    let mut out = Vec::new();
    for change in changes {
        let Change::StartCommand {
            workload,
            container,
            ..
        } = change
        else {
            continue;
        };
        let rolls = preview.rollouts.iter().find(|r| {
            r.workload == *workload
                && r.actions.contains(&RolloutAction::Roll)
                && r.replicas != Some(0)
                && r.strategy.as_deref() != Some("OnDelete")
        });
        let after = plan
            .objects
            .iter()
            .find(|o| workload_of(o).as_ref() == Some(workload))
            .and_then(|o| o.after.as_ref());
        let (Some(rollout), Some(after)) = (rolls, after) else {
            continue;
        };
        let checked = has_readiness(after, container.as_deref())?;
        let reason = if rollout.downtime {
            CommandUnprovenReason::StopsFirst
        } else if checked {
            continue;
        } else {
            CommandUnprovenReason::NoReadinessProbe
        };
        out.push(Warning::CommandUnproven {
            workload: workload.clone(),
            reason,
        });
    }
    Ok(out)
}

fn template_fields(object: &PlannedObject) -> Vec<String> {
    object
        .changes
        .iter()
        .filter(|c| c.path.starts_with("spec.template"))
        .map(|c| c.path.clone())
        .take(10)
        .collect()
}

/// The rollouts of `plan`.
#[expect(
    clippy::disallowed_methods,
    reason = "a plan write carries the raw object of any kind"
)]
fn rollouts(plan: &Plan) -> Result<Vec<Rollout>, ReadError> {
    let mut out: BTreeMap<WorkloadRef, Rollout> = BTreeMap::new();
    for object in &plan.objects {
        let Some(workload) = workload_of(object) else {
            continue;
        };
        let before = object.before.as_ref();
        let after = object.after.as_ref();
        let mut rollout = Rollout {
            workload: workload.clone(),
            actions: Vec::new(),
            from_replicas: None,
            replicas: replicas(after)?,
            strategy: None,
            downtime: false,
            readiness_probe: None,
            fields: Vec::new(),
        };
        match (before, after, &object.write) {
            (_, _, Write::Delete { .. }) => {
                rollout.actions.push(RolloutAction::Stop);
                rollout.replicas = None;
                rollout.downtime = true;
            }
            (None, Some(_), _) => rollout.actions.push(RolloutAction::Start),
            (Some(before), Some(after), _) => {
                let from = replicas(Some(before))?;
                // The template as written, compared whole: any change to it rolls the pods.
                if before.pointer("/spec/template") != after.pointer("/spec/template") {
                    let (kind, downtime) = strategy(workload.kind, after)?;
                    rollout.actions.push(RolloutAction::Roll);
                    rollout.downtime = downtime;
                    rollout.fields = template_fields(object);
                    rollout.strategy = kind;
                    rollout.readiness_probe = Some(has_readiness(after, None)?);
                }
                if from != rollout.replicas {
                    rollout.actions.push(RolloutAction::Scale);
                    rollout.from_replicas = from;
                }
            }
            _ => {}
        }
        if !rollout.actions.is_empty() {
            out.insert(workload, rollout);
        }
    }
    for warning in &plan.warnings {
        if let Warning::RestartNeeded { workloads } = warning {
            for workload in workloads {
                out.entry(workload.clone())
                    .or_insert_with(|| Rollout {
                        workload: workload.clone(),
                        actions: Vec::new(),
                        from_replicas: None,
                        replicas: None,
                        strategy: None,
                        downtime: false,
                        readiness_probe: None,
                        fields: Vec::new(),
                    })
                    .actions
                    .push(RolloutAction::PendingRestart);
            }
        }
    }
    Ok(out.into_values().collect())
}

/// The databases `plan` creates, and the names of those it deletes.
///
/// # Errors
///
/// When a database the plan creates does not read as its definition: its members would be a guess.
fn databases(
    plan: &Plan,
) -> Result<(Vec<DatabaseStart>, Vec<String>), zeabur_modules::NotReadable> {
    let mut starts = Vec::new();
    let mut deletes = Vec::new();
    for object in &plan.objects {
        let Some(provider) = DatabaseProvider::of(&object.target.api_version, &object.target.kind)
        else {
            continue;
        };
        if matches!(object.write, Write::Delete { .. }) {
            deletes.push(object.target.name.clone());
        } else if let (None, Some(after)) = (&object.before, object.after.as_ref()) {
            let after = DynamicObject {
                types: Some(kube::api::TypeMeta {
                    api_version: object.target.api_version.clone(),
                    kind: object.target.kind.clone(),
                }),
                metadata: ObjectMeta {
                    name: Some(object.target.name.clone()),
                    ..ObjectMeta::default()
                },
                data: after.clone(),
            };
            let database = (provider.database)("", &after, &Objects::default())?;
            starts.push(DatabaseStart {
                name: object.target.name.clone(),
                engine: provider.engine,
                instances: i32::try_from(database.members).unwrap_or(1),
            });
        }
    }
    Ok((starts, deletes))
}

/// The hosts the Ingresses and `HTTPRoutes` of the namespace serve now.
fn serving(objects: &ReadObjects) -> BTreeSet<String> {
    let ingresses = objects
        .snapshot
        .ingresses
        .iter()
        .filter_map(|i| i.spec.as_ref()?.rules.as_ref())
        .flatten()
        .filter_map(|r| r.host.clone());
    let routes = objects
        .http_routes
        .iter()
        .flat_map(|r| r.spec.hostnames.iter().flatten().cloned());
    ingresses.chain(routes).collect()
}

/// The hosts of the Ingresses and `HTTPRoutes` `plan` creates that do not serve yet, sorted and
/// without repeats: a second route for a host that serves (maintenance, a split route) starts
/// nothing.
fn domains(plan: &Plan, serving: &BTreeSet<String>) -> Result<Vec<String>, ReadError> {
    let mut out = BTreeSet::new();
    for object in plan.objects.iter().filter(|o| o.before.is_none()) {
        let Some(after) = object.after.as_ref() else {
            continue;
        };
        out.extend(hosts(&object.target.kind, after)?);
    }
    Ok(out.into_iter().filter(|h| !serving.contains(h)).collect())
}

/// The hosts that an Ingress or `HTTPRoute` serves; none for another kind.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
pub(super) fn hosts(kind: &str, object: &Value) -> Result<Vec<String>, ReadError> {
    Ok(match kind {
        "Ingress" => list_at::<IngressRule>(object, "/spec/rules")?
            .into_iter()
            .filter_map(|r| r.host)
            .collect(),
        "HTTPRoute" => list_at(object, "/spec/hostnames")?,
        _ => Vec::new(),
    })
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn mounts(template: &Value, volume: &str) -> Result<Vec<String>, ReadError> {
    Ok(
        list_at::<Container>(template, "/spec/template/spec/containers")?
            .into_iter()
            .flat_map(|c| c.volume_mounts.unwrap_or_default())
            .filter(|m| m.name == volume)
            .map(|m| m.mount_path)
            .collect(),
    )
}

fn data_loss(plan: &Plan, rollouts: &[Rollout]) -> Result<Vec<DataLoss>, ReadError> {
    let mut out = Vec::new();
    for object in &plan.objects {
        if object.target.plural == "persistentvolumeclaims"
            && matches!(object.write, Write::Delete { .. })
        {
            out.push(DataLoss {
                kind: DataLossKind::ClaimDeleted,
                workload: None,
                claim: Some(object.target.name.clone()),
                volume: None,
                mount_paths: Vec::new(),
            });
        }
        let Some(workload) = workload_of(object) else {
            continue;
        };
        let Some(before) = object.before.as_ref() else {
            continue;
        };
        let replaced = rollouts.iter().any(|r| {
            r.workload == workload
                && r.actions
                    .iter()
                    .any(|a| matches!(a, RolloutAction::Roll | RolloutAction::Stop))
                && r.strategy.as_deref() != Some("OnDelete")
        });
        if replaced {
            for volume in list_at::<Volume>(before, "/spec/template/spec/volumes")?
                .into_iter()
                .filter(|v| v.empty_dir.is_some())
            {
                out.push(DataLoss {
                    kind: DataLossKind::EmptyDir,
                    workload: Some(workload.clone()),
                    claim: None,
                    mount_paths: mounts(before, &volume.name)?,
                    volume: Some(volume.name),
                });
            }
        }
        // Kubernetes runs one when `replicas` is left out.
        let scaled_down = object.after.is_some()
            && replicas(Some(before))?.unwrap_or(1) > replicas(object.after.as_ref())?.unwrap_or(1);
        if replaced || scaled_down {
            for container in list_at::<Container>(before, "/spec/template/spec/containers")? {
                let env = container.env.iter().flatten();
                let mounts = container.volume_mounts.iter().flatten();
                let directory = container.image.as_deref().and_then(|image| {
                    zeabur_gaps::data_in_container(
                        image,
                        env.map(|v| (v.name.as_str(), v.value.as_deref())),
                        mounts.map(|m| m.mount_path.as_str()),
                    )
                });
                if let Some(directory) = directory {
                    out.push(DataLoss {
                        kind: DataLossKind::Container,
                        workload: Some(workload.clone()),
                        claim: None,
                        volume: None,
                        mount_paths: vec![directory.to_owned()],
                    });
                }
            }
        }
        if workload.kind == WorkloadKind::StatefulSet {
            let retention: StatefulSetPersistentVolumeClaimRetentionPolicy =
                read_at(before, "/spec/persistentVolumeClaimRetentionPolicy")?.unwrap_or_default();
            let policy = |when: &Option<String>| when.as_deref() == Some("Delete");
            let deleted = matches!(object.write, Write::Delete { .. });
            if (deleted && policy(&retention.when_deleted))
                || (scaled_down && policy(&retention.when_scaled))
            {
                for template in
                    list_at::<PersistentVolumeClaim>(before, "/spec/volumeClaimTemplates")?
                {
                    let name = template.metadata.name.unwrap_or_default();
                    out.push(DataLoss {
                        kind: DataLossKind::ClaimsOfStatefulSet,
                        workload: Some(workload.clone()),
                        claim: Some(name.clone()),
                        volume: None,
                        mount_paths: mounts(before, &name)?,
                    });
                }
            }
        }
    }
    Ok(out)
}

fn removals(plan: &Plan, request: &PlanRequest) -> Vec<Removal> {
    let edited = |object: &PlannedObject| {
        request.changes.iter().any(|change| {
            matches!(change, Change::Edit { resource, name, .. }
                if resource.resource == object.target.plural && *name == object.target.name)
        })
    };
    plan.objects
        .iter()
        .filter(|o| !matches!(o.write, Write::Delete { .. }) && o.before.is_some())
        .flat_map(|object| {
            let left_out = edited(object);
            object
                .changes
                .iter()
                .filter(|c| c.after.is_none())
                .filter_map(move |c| {
                    Some(Removal {
                        target: ObjectName {
                            kind: object.target.kind.clone(),
                            name: object.target.name.clone(),
                        },
                        path: c.path.clone(),
                        before: c.before.clone()?,
                        left_out_of_edit: left_out,
                    })
                })
        })
        .collect()
}

/// What `plan`, made for `request`, does once applied.
pub(crate) fn preview(
    plan: &Plan,
    request: &PlanRequest,
    serving: &BTreeSet<String>,
) -> Result<Preview, ApiError> {
    let unreadable = |error: ReadError| {
        ApiError::from(Problem::new(
            Kind::Invalid,
            format!("The plan has a field that cannot be previewed: {error}"),
        ))
    };
    let rollouts = rollouts(plan).map_err(unreadable)?;
    let (databases, deleted_databases) = databases(plan).map_err(|error| {
        ApiError::from(Problem::new(
            Kind::Invalid,
            format!("The plan creates a database that cannot be previewed: {error}"),
        ))
    })?;
    Ok(Preview {
        data_loss: data_loss(plan, &rollouts).map_err(unreadable)?,
        removals: removals(plan, request),
        databases,
        deleted_databases,
        domains: domains(plan, serving).map_err(unreadable)?,
        rollouts,
    })
}

/// Reads the routes the namespace serves now, when `plan` creates one, and previews it.
pub(super) async fn read(
    objects: &ProjectObjects<'_>,
    plan: &Plan,
    request: &PlanRequest,
) -> Result<Preview, ApiError> {
    let creates_route = plan
        .objects
        .iter()
        .any(|o| o.before.is_none() && matches!(o.target.kind.as_str(), "Ingress" | "HTTPRoute"));
    let serving = if creates_route {
        objects.get().await.map_or_default(serving)
    } else {
        BTreeSet::new()
    };
    preview(plan, request, &serving)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_plan::Target;

    use super::*;

    fn object(api_version: &str, kind: &str, name: &str, write: Write) -> PlannedObject {
        let creates = matches!(write, Write::Create { .. });
        let deletes = matches!(write, Write::Delete { .. });
        let body = json!({ "spec": {
            "replicas": 2, "instances": 2,
            "podTemplate": { "spec": { "containers": [] } },
            "volumeClaimTemplates": []
        } });
        PlannedObject {
            target: Target {
                api_version: api_version.to_owned(),
                kind: kind.to_owned(),
                plural: String::new(),
                name: name.to_owned(),
            },
            before: (!creates).then(|| body.clone()),
            after: (!deletes).then_some(body),
            before_yaml: None,
            after_yaml: None,
            changes: Vec::new(),
            owners: Vec::new(),
            resource_version: None,
            uid: None,
            write,
            change: None,
            warnings: Vec::new(),
            waits: false,
            raw_before: None,
            fills: Vec::new(),
            after_from_dry_run: false,
            conflicts: Vec::new(),
        }
    }

    fn create() -> Write {
        Write::create(json!({}))
    }

    fn plan_of(objects: Vec<PlannedObject>) -> Plan {
        Plan {
            objects,
            impact: Vec::new(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn a_database_of_each_engine_starts_with_its_members() {
        let kinds = [
            ("postgresql.cnpg.io/v1", "Cluster", Engine::Postgresql, 2),
            (
                "psmdb.percona.com/v1",
                "PerconaServerMongoDB",
                Engine::Mongodb,
                3,
            ),
            ("moco.cybozu.com/v1beta2", "MySQLCluster", Engine::Mysql, 2),
            ("k8s.mariadb.com/v1alpha1", "MariaDB", Engine::Mariadb, 2),
            ("dragonflydb.io/v1alpha1", "Dragonfly", Engine::Dragonfly, 2),
        ];
        let objects = kinds
            .iter()
            .map(|(api, kind, ..)| object(api, kind, "db", create()))
            .collect();
        let (starts, deletes) = databases(&plan_of(objects)).unwrap();
        let expected: Vec<_> = kinds
            .iter()
            .map(|(_, _, engine, instances)| (*engine, *instances))
            .collect();
        let found: Vec<_> = starts.iter().map(|d| (d.engine, d.instances)).collect();
        assert_eq!(found, expected);
        assert_eq!(deletes, Vec::<String>::new());
    }

    #[test]
    fn only_a_new_database_starts_and_a_deleted_one_is_named() {
        let delete = Write::Delete {
            uid: None,
            resource_version: Some("1".to_owned()),
        };
        let patch = Write::Patch {
            uid: "uid-web".to_owned(),
            operations: Vec::new(),
        };
        let (starts, deletes) = databases(&plan_of(vec![
            object("postgresql.cnpg.io/v1", "Cluster", "edited", patch),
            object("moco.cybozu.com/v1beta2", "MySQLCluster", "gone", delete),
            object("apps/v1", "Deployment", "web", create()),
        ]))
        .unwrap();
        assert_eq!(starts, Vec::new());
        assert_eq!(deletes, ["gone"]);
    }

    #[test]
    fn surge_and_unavailable_resolve_as_kubernetes_rounds_them() {
        let percent = |text: &str| IntOrString::String(text.to_owned());
        assert_eq!(resolve(Some(&percent("25%")), 1, true), 1);
        assert_eq!(resolve(Some(&percent("25%")), 1, false), 0);
        assert_eq!(resolve(Some(&percent("50%")), 3, true), 2);
        assert_eq!(resolve(Some(&IntOrString::Int(0)), 3, true), 0);
    }

    /// The workloads are as kube-apiserver answers them, with their defaults.
    #[test]
    fn a_strategy_says_when_no_pod_serves() {
        let deployment = |strategy: Value, replicas: i32| json!({"spec": {"replicas": replicas, "strategy": strategy}});
        let rolling = |surge: Value, unavailable: Value| {
            json!({"type": "RollingUpdate",
                   "rollingUpdate": {"maxSurge": surge, "maxUnavailable": unavailable}})
        };
        for (rolled, replicas, down) in [
            (json!({"type": "Recreate"}), 2, true),
            (rolling(json!("25%"), json!("25%")), 1, false),
            (rolling(json!(0), json!("100%")), 2, true),
            (rolling(json!(1), json!(1)), 1, true),
            (rolling(json!(1), json!(1)), 2, false),
            (rolling(json!(0), json!("25%")), 1, true),
            (rolling(json!(0), json!("25%")), 2, false),
        ] {
            let object = deployment(rolled, replicas);
            let (_, answer) = strategy(WorkloadKind::Deployment, &object).unwrap();
            assert_eq!(answer, down, "{object}");
        }
        let stateful_set = |replicas: i32| {
            json!({"spec": {"replicas": replicas, "updateStrategy": {"type": "RollingUpdate",
                "rollingUpdate": {"partition": 0}}}})
        };
        assert!(
            strategy(WorkloadKind::StatefulSet, &stateful_set(1))
                .unwrap()
                .1
        );
        assert!(
            !strategy(WorkloadKind::StatefulSet, &stateful_set(3))
                .unwrap()
                .1
        );
        let daemon_set = |surge: i32| {
            json!({"spec": {"updateStrategy": {"type": "RollingUpdate",
                "rollingUpdate": {"maxSurge": surge, "maxUnavailable": 1}}}})
        };
        assert!(strategy(WorkloadKind::DaemonSet, &daemon_set(0)).unwrap().1);
        assert!(!strategy(WorkloadKind::DaemonSet, &daemon_set(1)).unwrap().1);
    }

    #[test]
    fn a_database_that_does_not_read_as_its_definition_is_an_error() {
        let mut broken = object("moco.cybozu.com/v1beta2", "MySQLCluster", "db", create());
        broken.after = Some(json!({ "spec": "two" }));
        let error = databases(&plan_of(vec![broken])).unwrap_err();
        assert_eq!(
            (error.kind.as_str(), error.name.as_str()),
            ("MySQLCluster", "db")
        );
    }
}
