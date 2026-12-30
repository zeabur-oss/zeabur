//! Installing and removing Zeabur Catalog components, as the person.
//!
//! | Route | What it does |
//! |---|---|
//! | `POST /api/v1/cluster/components/{id}/plan` | what installing or removing the component writes, step by step, how far each step has come, what it waits for and which one may be written next; writes nothing |
//! | `POST /api/v1/cluster/components/{id}/apply` | writes the one step the request names, and answers with what it wrote and the plan after it |
//!
//! `plan` is also how a client reads progress, as often as it likes. It is made from the cluster
//! each time, so a client that comes back after its tab closed or the server restarted sees the
//! same as one that stayed. Only `apply` writes, and only the step the person reviewed: it names
//! the step and the objects the review listed. It writes nothing when that step is not the next
//! one, as when another tab wrote it, and answers `409` when the step has a write the review did
//! not list. No later step starts on its own.
//!
//! An install is the steps of [`zeabur_catalog_engine::install::install`]: each release's objects,
//! with the files of manifest releases downloaded and checked by
//! [`super::catalog::Catalog::manifests`], server-side applied with field manager `zeabur`. The
//! apply is not forced, so a field that another manager owns with another value fails the write
//! [ssa-conflicts]. The plan dry-runs the write of each object that exists and shows those fields,
//! and the step fails. The person can take the fields over: the request lists them, and the write
//! of the object is forced. A release often needs
//! the one before it (cert-manager's `ClusterIssuers` need its CRDs), so `apply` writes one step at
//! a time, with a dry run first. A component's health checks run once its steps are ready, and the
//! next component's steps wait for them. The server keeps nothing between calls, and calling
//! `apply` again writes the same objects, which changes nothing. A release with `skipIfPresent` is
//! left out when every CRD it lists exists and Zeabur did not write it.
//!
//! A component that adds values to another's release writes that release again, as
//! [`zeabur_catalog_engine::plan`] describes. Zeabur never changes a `HelmChartConfig` it did not
//! write: the plan warns, with the values to add, and leaves it as it is.
//!
//! A removal first writes again the releases the component added values to, then deletes, in
//! reverse order, the objects Zeabur wrote, except namespaces and CRDs: deleting a `HelmChart`
//! makes helm-controller uninstall its release, and what the catalog lists as `leftovers` stays.
//! Deleting a CRD deletes every object of its kind, including ones a person or another component
//! made, so the CRDs Zeabur wrote are added to the leftovers. It is refused while a component that
//! another tool or Zeabur installed needs this one, while objects of its custom resources exist
//! outside its namespaces, or while volumes use its CSI drivers [installers].
//!
//! A request sends `settingsVersions` with `values`. The UID and the settings must still match.
//! A controller may have written status since the review, so the apply uses the resource version
//! read with the settings during this request. A missing object must still be missing. The person's
//! layer of a chart release goes into the `spec.values` of the release's `HelmChartConfig`, which
//! helm-controller merges over the `HelmChart`'s values (the catalog's layer) [helm-controller].
//! Zeabur applies the layer with its own field manager, `zeabur-settings`, and the `HelmChart`
//! with `zeabur`; no write of `zeabur` names `spec.values`, so a value set with `kubectl` stays
//! [ssa]. The apply of the layer is forced: when the person saves a value at a key that `kubectl`
//! set, the person's value replaces it. kube-apiserver tracks each key of `spec.values`, so a key
//! that the person removes from the layer goes, and the other keys of its map stay. A key that
//! `kubectl` also set stays. The layer is written only when the plan changes it: a given layer, a
//! generated value or an update of the failure policy. Secret keys go into Secrets written before
//! the release. A later plan reads both back, so an upgrade keeps them, and a generated value is
//! never made again. A removal deletes the layer's `HelmChartConfig` and leaves the Secrets. A
//! `HelmChart`, `HelmChartConfig` or Secret that holds other content than the plan's is written
//! again. Zeabur refuses to write the layer when the cluster's `HelmChartConfig` has no
//! `spec.values`: helm-controller has it from v0.16.27.
//!
//! A component's namespaces get the Pod Security `enforce` level it declares, stricter or looser
//! than the one they have. The plan dry-runs the new label first: when Pod Security admission
//! warns that Pods in the namespace break it, such as another component's in a shared namespace,
//! the namespace keeps its level and the plan shows the warnings.
//!
//! A step whose chart failed also shows what the cluster holds apart from helm-controller's
//! answer ([`ChartState`]): the Job, the Helm release's latest record and the release's
//! workloads. Someone can deploy the release again outside the Job; the step stays failed, as
//! helm-controller says, and the plan says that the release was deployed after the Job failed.
//!
//! Every route is refused unless the person may do everything everywhere: writing a `HelmChart`
//! makes helm-controller run Helm as a cluster administrator.
//!
//! [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
//! [helm-controller]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/apis/helm.cattle.io/v1/types.go
//! [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
//! [ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::time::Instant;
use utoipa::ToSchema;
use zeabur_catalog::api::{ComponentFile, Snapshot};
use zeabur_catalog::cluster::{
    PersonCluster, Reads, SettingsVersion, request, resource_ref, target, to_zeabur,
};
use zeabur_catalog::format::component::{InlineRelease, Release};
use zeabur_catalog::format::input::Operation;
use zeabur_catalog::install::{BUILDER_AGENT, VELERO_LOCATION};
use zeabur_catalog::templates::{TemplateGroup, TemplateInput};
use zeabur_catalog::{InstallSource, Installation, zeabur};
use zeabur_catalog_engine as engine;
use zeabur_catalog_engine::apply::{ApplyError, ObjectWritten as EngineWritten, apply_next};
use zeabur_catalog_engine::cluster::{
    Cluster as EngineCluster, ClusterError as EngineClusterError,
};
use zeabur_catalog_engine::facts::Facts;
use zeabur_catalog_engine::inputs::{InputState, ReleaseSettings, Values, secret_key};
use zeabur_catalog_engine::install::{Refusal, Warning};
use zeabur_catalog_engine::job_failure::{self, Cause};
use zeabur_catalog_engine::objects::ServedResource as EngineServedResource;
use zeabur_catalog_engine::plan::{
    Action, Check, Op, Place, Plan, PlanError, Request, StepPlan, Write, holds,
};
use zeabur_catalog_engine::pod_security::Level;
use zeabur_catalog_engine::progress::{Awaited as EngineAwaited, Progress};
use zeabur_catalog_engine::steps::Step;
use zeabur_core::message::Message;
use zeabur_core::problem::{AppliedObject, Kind, Problem};
use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfig;
use zeabur_kube::helm_controller::helmcharts::HelmChart;
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::{Pod, Secret};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt, DynamicObject, FIELD_MANAGER, LogOptions, NamespaceObjects,
    ObjectTarget, ResourceRef,
};
use zeabur_model::PodSecurityLevel;
use zeabur_model::adapters::provenance::{
    HELM_RELEASE_NAME_ANNOTATION, HELM_RELEASE_NAMESPACE_ANNOTATION,
};
use zeabur_model::readiness::{self, Status as ReadyStatus};
use zeabur_modules::cloudnative_pg::crd::{self as cnpg, ClusterImageCatalog};
use zeabur_modules::cloudnative_pg::{CLUSTER_IMAGE_CATALOGS, CLUSTERS, Rollout, rollouts};
use zeabur_modules::zeabur_builder::{self, CLUSTER_BUILDERS};
use zeabur_modules::{try_parsed, try_parsed_all};

use super::catalog::Catalog;
use super::{require_admin, store_disks};
use crate::conflicts::conflicts;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::writes::{ClusterWrite, WriteTarget, after};

#[expect(
    clippy::disallowed_types,
    reason = "a chart value, whose schema the chart owns"
)]
type ChartValue = Value;

pub mod progress;
use progress::{ComponentProgress, Evidence, Observation};
mod settings;

const WHAT: &str = "installing components";

const WHY: &str = "installing a chart runs Helm as a cluster administrator.";

/// Install or remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ComponentAction {
    /// Install the component and what it needs.
    Install,
    /// Remove the component.
    Remove,
}

/// The version of the settings, null when no object holds them yet.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReleaseVersion(pub Option<SettingsVersion>);

/// What to plan.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentRequest {
    /// Install or remove.
    pub action: ComponentAction,
    /// For an install: what the person sets, by component. Send the same to `plan` and to every
    /// `apply`. A release or Secret key left out keeps what is on the cluster.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, SettingsSchema>)]
    pub values: Values,
    /// By `component/release`, null when absent. Required for each layer sent to plan and
    /// every release reviewed for an install step.
    #[serde(default)]
    pub settings_versions: BTreeMap<String, ReleaseVersion>,
    /// The fields Zeabur takes over from other field managers, by object: a write whose
    /// `conflicts` are all listed is forced. Send the same to `plan` and to every `apply`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub take_over: Vec<TakeOver>,
}

/// Which step of a reviewed plan to write.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentStepRequest {
    /// What was planned: the same as `plan` was asked.
    #[serde(flatten)]
    pub request: ComponentRequest,
    /// The catalog release the plan was made from; `409` when Zeabur has read another since.
    pub catalog_version: String,
    /// The step to write.
    pub step: ReviewedStep,
}

/// A step as the person reviewed it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedStep {
    /// The step's `id`.
    pub id: String,
    /// The writes the reviewed plan listed for it; `409` when it now has another.
    pub writes: Vec<ReviewedObject>,
}

/// An object that a step writes, as the person reviewed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedObject {
    /// What the write does.
    pub op: WriteOp,
    /// The object's kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its namespace, as the plan showed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// The `metadata.uid` of the object to delete, as the plan showed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
}

impl ReviewedObject {
    fn of(write: &ObjectWrite) -> Self {
        Self {
            op: write.op,
            kind: write.kind.clone(),
            name: write.name.clone(),
            namespace: write.namespace.clone(),
            uid: write.uid.clone(),
        }
    }

    /// Whether this is the review of `write`. A plan shows a namespace for a cluster-scoped
    /// object while the cluster does not serve its kind yet, so a missing one matches any.
    fn covers(&self, write: &ObjectWrite) -> bool {
        self.op == write.op
            && self.kind == write.kind
            && self.name == write.name
            && (self.namespace.is_none()
                || write.namespace.is_none()
                || self.namespace == write.namespace)
    }
}

pub use zeabur_plan::{FieldConflict, TakeOver};

/// How far a step or check has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    /// Not written yet.
    Pending,
    /// Written; the cluster works on it.
    Waiting,
    /// Done.
    Ready,
    /// It will not get ready without a change.
    Failed,
}

/// What a write does to its object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WriteOp {
    /// Server-side apply: creates the object or writes it again.
    Apply,
    /// Deletes the object.
    Delete,
}

/// One write of a step.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectWrite {
    /// What the write does.
    pub op: WriteOp,
    /// The object's kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its namespace, for a namespaced object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// The `metadata.uid` of the object to delete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// The object as it is written, YAML; absent for a deletion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yaml: Option<String>,
    /// What kube-apiserver warned about when the plan dry-ran the write, as the text of its
    /// `Warning` headers. The plan dry-runs the change of a Namespace that exists, so Pod
    /// Security admission names the Pods in it that break the `enforce` level the component
    /// declares [k8s-psa-labels]; empty for other writes. When a Pod breaks it, the namespace
    /// keeps the level it has.
    ///
    /// [k8s-psa-labels]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The fields another field manager owns with another value, from a dry run of the write.
    /// The step fails on them unless the request takes them over.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<FieldConflict>,
    /// The write is forced, so Zeabur takes over the fields of `conflicts`.
    #[serde(default)]
    pub take_over: bool,
}

/// What `apply` wrote, and the plan as it is after the writes.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentApplied {
    /// The plan after the writes, as `plan` answers it.
    pub plan: ComponentPlan,
    /// Each object written, in order; empty when the step was not the next one.
    pub written: Vec<AppliedObject>,
}

/// One step: a release's objects.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentStep {
    /// Names the step in `next` and in `apply`. It stays the same while the plan is carried out.
    pub id: String,
    /// The component.
    pub component: String,
    /// The release.
    pub release: String,
    /// How far it has come.
    pub state: StepState,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What it waits for, while it is `waiting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<Awaited>,
    /// What it writes or deletes.
    pub writes: Vec<ObjectWrite>,
    /// What the cluster holds of the chart of a failed step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartState>,
}

/// The object that a step or check waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Awaited {
    /// Its kind.
    pub kind: String,
    /// Its namespace, where it has one and exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Its name; absent for a check that selects its objects by label and finds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The kstatus reason, such as `JobRunning`; absent while nothing can be judged, as for a
    /// `HelmChart` whose Job helm-controller has not created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl From<&EngineAwaited> for Awaited {
    fn from(on: &EngineAwaited) -> Self {
        Self {
            kind: on.kind.clone(),
            namespace: on.namespace.clone(),
            name: on.name.clone(),
            reason: on.reason.map(|reason| reason.to_string()),
        }
    }
}

/// What the cluster holds of a chart, apart from helm-controller's answer: the Job, the Helm
/// release and its workloads, each read on its own.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChartState {
    /// The Job the chart's `status.jobName` names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<ChartJob>,
    /// The latest record of the Helm release, from the labels of its release Secret
    /// [helm-secrets]; absent when Helm has none.
    ///
    /// [helm-secrets]: https://github.com/helm/helm/blob/c2ea120b154b7730cdd7c23a821f1842696ad76e/pkg/storage/driver/secrets.go#L240-L270
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<HelmRecord>,
    /// The Deployments, StatefulSets and DaemonSets of the release: those whose
    /// `meta.helm.sh/release-name` and `meta.helm.sh/release-namespace` name it.
    pub workloads: usize,
    /// How many of them are ready, by kstatus.
    pub ready_workloads: usize,
    /// The release was deployed after the Job failed: another tool or person deployed it, and
    /// helm-controller's next Job may change it.
    pub deployed_outside: bool,
}

/// The installer diagnosis, without raw logs or presentation text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ChartJobFailure {
    /// Another manager owns a field Helm needs to write.
    FieldConflict,
    /// Helm timed out waiting for the release.
    Timeout,
    /// The requested chart or version was not found.
    ChartNotFound,
    /// The installer image could not be pulled.
    ImagePull,
    /// No Pod of this Job remains.
    Gone,
    /// The Pod or its log could not be read.
    Unreadable,
    /// No more specific diagnosis is available.
    Other,
}

/// A Job of helm-controller.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChartJob {
    /// Namespace where helm-controller runs the Job.
    pub namespace: String,
    /// A diagnosis from the installer Pod, without its logs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<ChartJobFailure>,
    /// Its name.
    pub name: String,
    /// When it failed: the `lastTransitionTime` of its `Failed` condition; absent while it has
    /// not failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<Timestamp>,
}

/// A record of a Helm release.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HelmRecord {
    /// The revision (`version` label).
    pub revision: u64,
    /// Helm's status, such as `deployed` or `failed` (`status` label).
    pub status: String,
    /// When Helm last wrote the record: its `modifiedAt` label, else `createdAt`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<Timestamp>,
}

/// One health check of the catalog, run once the component's steps are ready. The steps of the
/// components after it wait for it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentCheck {
    /// The component.
    pub component: String,
    /// The check.
    pub name: String,
    /// How far it has come; `pending` until every step is ready.
    pub state: StepState,
    /// What to do when it does not pass in time.
    pub advice: String,
    /// Why it failed: the object, and its kstatus reason or the condition that says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What it waits for, while it is `waiting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<Awaited>,
    /// How long it may take once every step is ready, in seconds.
    pub timeout_seconds: i64,
}

/// What to know before installing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum ComponentWarning {
    /// The catalog's tests have not passed the component on this distribution and platform.
    #[serde(rename_all = "camelCase")]
    Untested {
        /// The component.
        component: String,
    },
    /// The component's namespaces allow pods more than the `restricted` Pod Security level.
    #[serde(rename_all = "camelCase")]
    Privileged {
        /// The component.
        component: String,
        /// `baseline` or `privileged`.
        level: PodSecurityLevel,
    },
    /// Another tool installed or configured a component the install adds values to, so Zeabur
    /// leaves it as it is.
    #[serde(rename_all = "camelCase")]
    Unchanged {
        /// The component.
        component: String,
        /// The values to add to it, YAML.
        values: String,
    },
    /// The component runs on some of the nodes' architectures only.
    #[serde(rename_all = "camelCase")]
    SomeNodes {
        /// The component.
        component: String,
        /// The architectures of nodes it does not run on.
        others: Vec<String>,
        /// Its charts select nodes by `kubernetes.io/arch`. When false, its pods can go to nodes
        /// it does not run on.
        selected: bool,
    },
    /// The install moves databases to a new image, and their operator restarts their members one
    /// at a time.
    #[serde(rename_all = "camelCase")]
    Restarts {
        /// The component.
        component: String,
        /// The databases, by namespace and name.
        databases: Vec<RestartingDatabase>,
    },
}

/// A database that restarts on a new image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestartingDatabase {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// How many members it runs. A database of one member stops while it restarts.
    pub members: i64,
}

impl From<Rollout> for RestartingDatabase {
    fn from(rollout: Rollout) -> Self {
        Self {
            namespace: rollout.namespace,
            name: rollout.name,
            members: rollout.members,
        }
    }
}

impl From<Warning> for ComponentWarning {
    fn from(warning: Warning) -> Self {
        match warning {
            Warning::Untested { component } => Self::Untested { component },
            Warning::Privileged { component, level } => Self::Privileged {
                component,
                level: match level {
                    Level::Privileged => PodSecurityLevel::Privileged,
                    Level::Baseline => PodSecurityLevel::Baseline,
                    Level::Restricted => PodSecurityLevel::Restricted,
                },
            },
            Warning::Unchanged { component, values } => Self::Unchanged { component, values },
            Warning::SomeNodes {
                component,
                others,
                selected,
            } => Self::SomeNodes {
                component,
                others,
                selected,
            },
        }
    }
}

/// A chart release of a component in the plan, with the person's layer the plan writes.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentRelease {
    /// The component.
    pub component: String,
    /// The release, the key in `values.<component>.releases`.
    pub release: String,
    /// The object holding the current settings, or null if it does not exist.
    pub settings_version: ReleaseVersion,
    /// Assignments by input name. Inline releases store each value under its name.
    pub patches: BTreeMap<String, Vec<ComponentPatch>>,
    /// An inline release: its values are its inputs', which patch its objects, not Helm values.
    pub inline: bool,
    /// The catalog's values, which the layer goes over.
    #[schema(value_type = Object)]
    pub catalog: Map<String, ChartValue>,
    /// The person's layer: the given one, else the one on the cluster, with the values Zeabur
    /// generates.
    #[schema(value_type = Object)]
    pub layer: Map<String, ChartValue>,
    /// Paths of generated values, including those already held.
    pub generated: Vec<String>,
    /// What is wrong with the values. `apply` refuses while one is here.
    pub problems: Vec<ReleaseProblem>,
    /// The plan writes the layer.
    pub write: bool,
}

/// Why `apply` refuses a value of a release.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseProblem {
    /// The dotted path of the value; empty for the values as a whole.
    pub at: String,
    /// `<path>: <what is wrong>`, in English.
    pub detail: String,
    /// What is wrong, for a client to word. The refusals of a schema have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Message>,
}

/// One assignment in a release's values. A literal accompanies the input until it is cleared.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ComponentPatch {
    /// The keys and list indices of the value.
    pub path: Vec<String>,
    /// The literal, or `$value` for the value of the input.
    #[schema(value_type = Value)]
    pub value: ChartValue,
}

/// What a component asks for, in catalog order.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ComponentForm {
    /// Fields a person supplies.
    pub inputs: Vec<TemplateInput>,
    /// Headings for the fields.
    pub groups: Vec<TemplateGroup>,
}

/// A Secret key of a component in the plan. Its value stays on the server.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentSecret {
    /// The component.
    pub component: String,
    /// The key, `namespace/name/key`, the key in `values.<component>.secrets`.
    pub key: String,
    /// The input that supplies this key.
    pub input: String,
    /// Where the plan's value comes from.
    #[schema(value_type = InputStateSchema)]
    pub state: InputState,
}

/// What installing or removing a component writes, and how far it has come.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentPlan {
    /// The safe summary for the page and terminal.
    pub progress: ComponentProgress,
    /// Install or remove.
    pub action: ComponentAction,
    /// The catalog release it is made from; send it to `apply`.
    pub catalog_version: String,
    /// The components it installs, the ones needed first; the one it removes.
    pub components: Vec<String>,
    /// The steps, in order.
    pub steps: Vec<ComponentStep>,
    /// The health checks; none for a removal.
    pub checks: Vec<ComponentCheck>,
    /// What to know.
    pub warnings: Vec<ComponentWarning>,
    /// Forms by component id.
    pub forms: BTreeMap<String, ComponentForm>,
    /// The chart releases of the components it installs, in order; none for a removal.
    pub releases: Vec<ComponentRelease>,
    /// The Secret keys of the components it installs, in order; none for a removal. `apply`
    /// refuses while one is `missing`.
    pub secrets: Vec<ComponentSecret>,
    /// What a removal leaves, as the catalog lists it (`customresourcedefinitions`,
    /// `secrets/<name>`).
    pub leftovers: Vec<String>,
    /// Every step and check is ready.
    pub done: bool,
    /// The `id` of the step that `apply` may write now. Absent while the plan is done, waits,
    /// needs a value or has failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl ComponentPlan {
    /// The step of [`Self::next`], as someone who read this plan reviewed it.
    #[must_use]
    pub fn reviewed_next(&self) -> Option<ReviewedStep> {
        let step = self.next_step()?;
        Some(ReviewedStep {
            id: step.id.clone(),
            writes: step.writes.iter().map(ReviewedObject::of).collect(),
        })
    }

    fn next_step(&self) -> Option<&ComponentStep> {
        let next = self.next.as_ref()?;
        self.steps.iter().find(|step| step.id == *next)
    }
}

/// What a person sets for one component: the person's layer of each release, and the value of
/// each Secret key.
#[derive(ToSchema)]
#[schema(as = Settings)]
#[serde(rename_all = "camelCase")]
#[expect(dead_code, reason = "only its schema is used")]
struct SettingsSchema {
    /// The person's layer of each release, by release name: for a chart release, Helm values
    /// that helm-controller merges over the catalog's; for an inline release, the value of each
    /// input by name. A release given here replaces the layer on the cluster; a release left out
    /// keeps it.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, Object>)]
    releases: (),
    /// The value of each Secret key, by `namespace/name/key`. An empty text is no value.
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

/// Where the value of a Secret key comes from.
#[derive(ToSchema)]
#[schema(as = InputState)]
#[serde(rename_all = "camelCase")]
#[expect(dead_code, reason = "only its schema is used")]
enum InputStateSchema {
    /// The person gives it.
    Given,
    /// The Secret on the cluster has it.
    Kept,
    /// Zeabur makes it: random bytes.
    Generated,
    /// None, and none is needed: the key is created empty.
    Empty,
    /// None, and the install needs one.
    Missing,
}

/// A plan, as the page shows it and as the engine writes it.
struct Planned {
    view: ComponentPlan,
    plan: Plan,
    reads: settings::Versions,
}

/// What installing or removing component `id` writes, and how far each step has come; writes
/// nothing. `403` unless the person may do everything everywhere; `503` while Zeabur has never
/// read the catalog; `409` when settings changed, the component was installed by someone else, or
/// another component needs it; `422` when Zeabur cannot install it on this cluster. A required
/// Secret key without a value is `missing` in the plan, and values that fail an input's checks are
/// its `problems`.
#[utoipa::path(post, path = "/api/v1/cluster/components/{id}/plan", tag = "cluster",
    operation_id = "planComponent", request_body = ComponentRequest,
    params(("id" = String, Path)),
    responses((status = 200, body = ComponentPlan),
              Problems<403>,
              Problems<409>,
              Problems<422>,
              Problems<503>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(id): Path<String>,
    Json(request): Json<ComponentRequest>,
) -> Result<Json<ComponentPlan>, ApiError> {
    require_admin(cluster.as_ref(), WHAT, WHY).await?;
    let world = World::read(&state, cluster.as_ref()).await?;
    let Planned { view, plan, .. } = world.plan(cluster.as_ref(), &id, &request, None).await?;
    // Nothing Zeabur wrote is left once a removal ends, so what is still installed counts, read
    // after the plan: helm-controller deletes the release before the `HelmChart`.
    if request.action == ComponentAction::Remove
        && !plan.ours
        && World::read(&state, cluster.as_ref())
            .await?
            .installed_elsewhere(&id)
    {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!("Zeabur did not install {id}, so it does not remove it."),
        )));
    }
    Ok(Json(view))
}

/// Writes the step the request names, dry run first, and answers with each object written and the
/// plan after it. It writes nothing when that step is not the plan's `next`. `409` when Zeabur has
/// read another catalog release, settings changed, or the step has a write the review did not list;
/// `422` while a required Secret key has no value or a release's values fail its inputs.
#[utoipa::path(post, path = "/api/v1/cluster/components/{id}/apply", tag = "cluster",
    operation_id = "applyComponent", request_body = ComponentStepRequest,
    params(("id" = String, Path)),
    responses((status = 200, body = ComponentApplied),
              Problems<403>,
              Problems<409>,
              Problems<422>,
              Problems<503>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(id): Path<String>,
    Json(asked): Json<ComponentStepRequest>,
) -> Result<Json<ComponentApplied>, ApiError> {
    let ComponentStepRequest {
        request,
        catalog_version,
        step: reviewed,
    } = asked;
    require_admin(cluster.as_ref(), WHAT, WHY).await?;
    // A plan generates new values until its Secret exists, so of two applies of one step the
    // second plans after the first has written it.
    let one_at_a_time = Arc::clone(&state.component_step).lock_owned().await;
    let world = World::read(&state, cluster.as_ref()).await?;
    let version = &world.snapshot.index.catalog.version;
    if catalog_version != *version {
        return Err(ApiError::from(Problem::new(
            Kind::Changed,
            format!("Zeabur now reads Zeabur Catalog {version}. Review the plan again."),
        )));
    }
    let Planned {
        view,
        mut plan,
        reads,
    } = world
        .plan(cluster.as_ref(), &id, &request, Some(&reviewed))
        .await?;
    if let Some(missing) = &plan.missing {
        return Err(refusal(missing));
    }
    if let Some((release, problem)) =
        (view.releases.iter()).find_map(|r| Some((r.release.as_str(), r.problems.first()?)))
    {
        return Err(refused_value(release, problem));
    }
    let Some(step) = view.next_step().filter(|step| step.id == reviewed.id) else {
        return Ok(Json(ComponentApplied {
            plan: view,
            written: Vec::new(),
        }));
    };
    for write in &step.writes {
        let Some(review) = reviewed.writes.iter().find(|r| r.covers(write)) else {
            return Err(ApiError::from(Problem::new(
                Kind::Changed,
                format!(
                    "The plan now writes {} {}, which it did not when it was reviewed.",
                    write.kind, write.name
                ),
            )));
        };
        if write.uid.is_some() && review.uid != write.uid {
            let object = format!("{} {}", write.kind, write.name);
            return Err(ApiError::from(zeabur_apply::refusals::replaced(&object)));
        }
    }
    let installs = completes_install(&request, &view, step);
    let shared = Arc::clone(&cluster);
    let written = zeabur_apply::to_end(async move {
        settings::guard(&mut plan, &reads);
        let written = apply_step(shared.as_ref(), &plan, &reads).await;
        drop(one_at_a_time);
        written
    })
    .await?;
    if installs
        && !written.is_empty()
        && let Some((listed, _)) = world.snapshot.components.get_key_value(&id)
    {
        let installed = zeabur_telemetry::Feature::ComponentInstalled(listed.clone());
        crate::used::tell(&state, installed);
    }
    match world
        .plan(cluster.as_ref(), &id, &request, Some(&reviewed))
        .await
    {
        Ok(Planned { view: plan, .. }) => Ok(Json(ComponentApplied { plan, written })),
        Err(error) => Err(after(error, written)),
    }
}

/// Whether Zeabur plans a component installed as `source`: one it installed, or one that no tool
/// it knows manages. It refuses the others.
pub(crate) const fn plans(source: InstallSource) -> bool {
    matches!(source, InstallSource::Zeabur | InstallSource::Other)
}

fn inline_releases(file: &ComponentFile) -> impl Iterator<Item = &InlineRelease> {
    file.declaration.releases.iter().filter_map(|r| match r {
        Release::Inline(inline) => Some(inline),
        Release::Helm(_) | Release::Manifest(_) | Release::Unknown => None,
    })
}

#[expect(clippy::disallowed_types, reason = "component objects of any kind")]
fn objects_of(release: &InlineRelease) -> Result<Vec<DynamicObject>, ApiError> {
    serde_saphyr::from_multiple::<Option<DynamicObject>>(&release.manifests)
        .map(|objects| objects.into_iter().flatten().collect())
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))
}

/// The resource `object` is read as; `None` when the cluster does not serve it.
#[expect(clippy::disallowed_types, reason = "component objects of any kind")]
fn served_as<'a>(
    served: &'a [EngineServedResource],
    object: &DynamicObject,
) -> Option<&'a EngineServedResource> {
    let types = object.types.as_ref()?;
    let group = types.api_version.rsplit_once('/').map_or("", |(g, _)| g);
    served
        .iter()
        .find(|r| r.group == group && r.kind == types.kind)
}

/// The group and resource of each object that [`inline_unstarted`] and [`zeaburs_outdated`] may
/// read by name for the components of `snapshot`. They read none that the cluster does not serve.
pub(crate) async fn read_by_name(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
) -> Result<BTreeSet<(String, String)>, ApiError> {
    let served = EngineCluster::served_resources(&PersonCluster::new(cluster))
        .await
        .map_err(|e| ApiError::from(to_zeabur(e).into_problem("what the cluster serves")))?;
    let mut read = BTreeSet::new();
    for (id, file) in &snapshot.components {
        let mut objects =
            zeabur::objects(id).map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
        for release in inline_releases(file) {
            objects.extend(objects_of(release)?);
        }
        read.extend(
            objects
                .iter()
                .filter_map(|object| served_as(&served, object))
                .map(|r| (r.group.clone(), r.resource.clone())),
        );
    }
    Ok(read)
}

/// The inline releases of a component Zeabur installed that it has not started: none of their
/// objects exist. A component installed before the catalog added such a release lacks it until
/// its plan is applied again.
pub(crate) async fn inline_unstarted(
    cluster: &dyn Cluster,
    file: &ComponentFile,
    facts: &Facts,
) -> Result<Vec<String>, ApiError> {
    let releases = inline_releases(file)
        .map(|r| objects_of(r).map(|objects| (r, objects)))
        .collect::<Result<Vec<_>, _>>()?;
    if releases.is_empty() {
        return Ok(Vec::new());
    }
    let mut unstarted = Vec::new();
    for (release, objects) in releases {
        let mut started = false;
        for object in &objects {
            let (Some(types), Some(name)) = (&object.types, object.metadata.name.as_deref()) else {
                continue;
            };
            let Some(resource) = served_as(&facts.served, object) else {
                continue;
            };
            let namespace = resource.namespaced.then(|| {
                object
                    .metadata
                    .namespace
                    .as_deref()
                    .unwrap_or(&release.namespace)
            });
            let what = format!("{} {name}", types.kind);
            if cluster
                .find_object(
                    &ResourceRef::new(
                        &resource.group,
                        &resource.version,
                        &resource.resource,
                        &resource.kind,
                    ),
                    namespace,
                    name,
                )
                .await
                .map_err(|e| ApiError::from(e.into_problem(&what)))?
                .is_some()
            {
                started = true;
                break;
            }
        }
        if !started {
            unstarted.push(release.name.clone());
        }
    }
    Ok(unstarted)
}

/// Whether the plan of `installation` writes Zeabur's own objects for it again: Zeabur [`plans`]
/// it, wrote those objects, and one of them is now missing or does not hold what this Zeabur
/// writes ([`holds`]). None found means Zeabur did not install the component, so nothing is out
/// of date.
pub(crate) async fn zeaburs_outdated(
    cluster: &dyn Cluster,
    installation: &Installation,
) -> Result<bool, ApiError> {
    if !plans(installation.source) {
        return Ok(false);
    }
    let component = installation.component.as_str();
    let objects =
        zeabur::objects(component).map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
    let mut written = false;
    let mut stale = false;
    for desired in &objects {
        let (Some(resource), Some(name)) =
            (zeabur::resource(desired), desired.metadata.name.as_deref())
        else {
            continue;
        };
        let what = format!("{} {name}", resource.kind);
        let found = cluster
            .find_object(&resource, desired.metadata.namespace.as_deref(), name)
            .await
            .map_err(|e| ApiError::from(e.into_problem(&what)))?;
        written |= found.is_some();
        stale |= match found {
            Some(found) => !holds(desired, &found)?,
            None => true,
        };
    }
    Ok(written && stale)
}

/// Whether writing `step` completes an install: it is the last step not ready, written for the
/// first time.
fn completes_install(
    request: &ComponentRequest,
    plan: &ComponentPlan,
    step: &ComponentStep,
) -> bool {
    request.action == ComponentAction::Install
        && step.state == StepState::Pending
        && plan
            .steps
            .iter()
            .filter(|s| s.state != StepState::Ready)
            .count()
            == 1
}

/// The fields other managers own at one place of a plan, with other values than Zeabur's.
type Conflicts = Vec<(Place, Vec<FieldConflict>)>;

/// What a plan is made against.
struct World {
    snapshot: Arc<Snapshot>,
    catalog: Arc<Catalog>,
    facts: Facts,
    /// The labels of every namespace Zeabur writes.
    labels: BTreeMap<String, String>,
    /// Zeabur's own objects of each component.
    extra: BTreeMap<String, Vec<Step>>,
    now: Timestamp,
    /// [`crate::Settings::acme_registration`].
    acme_registration: bool,
}

impl World {
    /// Whether the cluster has a Helm release of component `id`, or its distribution brings it.
    fn installed_elsewhere(&self, id: &str) -> bool {
        let facts = &self.facts.cluster;
        let releases = self.snapshot.components.get(id).into_iter();
        releases
            .flat_map(|file| &file.declaration.releases)
            .filter_map(Release::helm)
            .any(|r| {
                let release = format!("{}/{}", r.namespace, r.helm_name());
                facts.helm_releases.contains(&release)
            })
            || zeabur_catalog::detect(&self.snapshot, &[], facts)
                .iter()
                .flat_map(|capability| &capability.installations)
                .any(|i| {
                    i.component == id
                        && matches!(i.source, InstallSource::K3s | InstallSource::Rke2)
                })
    }

    async fn read(state: &AppState, cluster: &dyn Cluster) -> Result<Self, ApiError> {
        let (snapshot, _) = super::catalog::read(state).await?;
        let facts = engine::facts::facts(&PersonCluster::new(cluster))
            .await
            .map_err(super::facts_problem)?;
        if !facts
            .served
            .iter()
            .any(|r| r.group == HelmChart::GROUP && r.kind == HelmChart::KIND)
        {
            return Err(ApiError::from(Problem::new(
                Kind::Invalid,
                "Zeabur installs components with helm-controller, which K3s and RKE2 run, and \
                 this cluster has none. To install with Helm, Flux or Argo CD, print the \
                 component with `zeaburctl components export <id> --format helm|flux|argocd`.",
            )));
        }
        let extra = zeabur::extra(&snapshot)
            .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
        Ok(Self {
            snapshot,
            catalog: Arc::clone(&state.catalog),
            facts,
            labels: zeabur::namespace_labels(),
            extra,
            now: (state.clock)(),
            acme_registration: state.settings.acme_registration,
        })
    }

    /// The plan of `request` for `id`. The write of each object another manager owns fields of
    /// is dry-run unforced first; the request takes the fields over, or the step fails.
    async fn plan(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        request: &ComponentRequest,
        reviewed: Option<&ReviewedStep>,
    ) -> Result<Planned, ApiError> {
        let mut world = engine::plan::World::new(
            &self.snapshot,
            &self.facts,
            &self.labels,
            &self.extra,
            &|_, _, _, _| None,
            self.now,
        );
        if !self.acme_registration {
            world = world.without_acme_registration();
        }
        let action = match request.action {
            ComponentAction::Install => Action::Install,
            ComponentAction::Remove => Action::Remove,
        };
        let downloads = world.downloads(action, id).map_err(plan_problem)?;
        let manifests = self.catalog.manifests(downloads).await?;
        let reads = Reads::default();
        let denied = std::sync::Mutex::default();
        let person = PersonCluster::new(cluster)
            .recording(&reads)
            .track_denials(&denied);
        let mut asked = Request {
            action,
            component: id,
            given: &request.values,
            manifests: &manifests,
            take_over: &[],
        };
        let mut random = zeabur::fill_random;
        let failed = |error| {
            let mut problem = settings::plan_error(self, request, &reads, error);
            if problem.0.kind == Kind::Forbidden
                && let Some(read) = denied
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
            {
                problem.0.deny(read);
            }
            problem
        };
        let mut plan = world
            .plan(&person, &asked, &mut random)
            .await
            .map_err(failed)?;
        let conflicts = conflicts_of(cluster, &plan).await?;
        let taken: Vec<Place> = conflicts
            .iter()
            .filter(|(place, found)| takes_over(&request.take_over, place, found))
            .map(|(place, _)| place.clone())
            .collect();
        if !taken.is_empty() {
            asked.take_over = &taken;
            plan = world
                .plan(&person, &asked, &mut random)
                .await
                .map_err(failed)?;
        }
        let reads = reads
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let releases = settings::checked(self, &plan, &reads, request, reviewed)?;
        let view = self
            .view(
                cluster,
                ComponentProgress::new(id, request.action),
                &plan,
                releases,
                &conflicts,
                &taken,
            )
            .await?;
        Ok(Planned { view, plan, reads })
    }

    async fn view(
        &self,
        cluster: &dyn Cluster,
        progress: ComponentProgress,
        plan: &Plan,
        mut releases: Vec<ComponentRelease>,
        conflicts: &Conflicts,
        taken: &[Place],
    ) -> Result<ComponentPlan, ApiError> {
        let action = progress.action;
        let mut warnings: Vec<ComponentWarning> = plan
            .warnings
            .iter()
            .cloned()
            .map(ComponentWarning::from)
            .collect();
        if action == ComponentAction::Install {
            warnings.extend(restarts(cluster, plan).await?);
            check_upgrade(cluster, &mut releases).await?;
            for (component, release, problem) in store_disks::refused(cluster, plan).await? {
                if let Some(shown) =
                    (releases.iter_mut()).find(|r| r.component == component && r.release == release)
                {
                    shown.problems.push(problem);
                }
            }
        }
        let mut view = ComponentPlan {
            progress,
            action,
            catalog_version: self.snapshot.index.catalog.version.clone(),
            components: plan.components.clone(),
            steps: (plan.steps.iter().enumerate())
                .map(|(i, step)| {
                    let earlier = plan.steps.get(..i).unwrap_or_default();
                    step_view(step_id(step, earlier), step, conflicts, taken)
                })
                .collect(),
            checks: plan.checks.iter().map(check_view).collect(),
            warnings,
            releases,
            forms: forms(plan, &self.snapshot),
            secrets: secrets(plan, &self.snapshot),
            leftovers: plan.leftovers.clone(),
            done: plan.done,
            next: None,
        };
        let mut observed = None;
        if action == ComponentAction::Install {
            for (step, shown) in plan.steps.iter().zip(&mut view.steps) {
                if step.progress == Progress::Pending {
                    break;
                }
                if let Some((state, evidence)) = chart_of(cluster, step).await? {
                    if evidence.unconfirmed {
                        shown.state = StepState::Waiting;
                        shown.waits_for.clone_from(&evidence.job);
                    }
                    if shown.state != StepState::Ready {
                        shown.chart = Some(state);
                        observed = Some(evidence);
                    }
                }
                if shown.state != StepState::Ready {
                    break;
                }
            }
        }
        progress::summarize(
            &mut view,
            plan.held,
            plan.missing.is_some(),
            &self.facts,
            observed,
        );
        view.done = view.progress.verdict == progress::Verdict::Done;
        Ok(view)
    }
}

/// A submitted layer can omit a setting while the installed release still depends on it.
async fn check_upgrade(
    cluster: &dyn Cluster,
    releases: &mut [ComponentRelease],
) -> Result<(), ApiError> {
    const LOCATION: &str = "configuration.backupStorageLocation";
    for release in releases {
        let (at, detail, key) = match (release.component.as_str(), release.release.as_str()) {
            ("velero", "velero")
                if engine::inputs::lookup(&release.layer, LOCATION)
                    .and_then(ChartValue::as_array)
                    .is_some_and(|locations| !locations.is_empty())
                    || super::backups::location_in_settings(cluster).await?
                    || super::backups::location_reads_chart_keys(cluster).await? =>
            {
                (LOCATION, VELERO_LOCATION, "problem.summary.veleroLocation")
            }
            ("zeabur-builder", "builder") if loses_agent(cluster, release).await? => (
                "agent.enabled",
                BUILDER_AGENT,
                "problem.summary.builderAgent",
            ),
            _ => continue,
        };
        release.problems.push(ReleaseProblem {
            at: at.to_owned(),
            detail: detail.to_owned(),
            summary: Some(Message::new(key)),
        });
    }
    Ok(())
}

/// The new chart refuses the value `agent`. Without it, Helm deletes the `ClusterBuilder` that the
/// old chart made, unless the live object tells it not to.
async fn loses_agent(cluster: &dyn Cluster, release: &ComponentRelease) -> Result<bool, ApiError> {
    let on = |value: &ChartValue| value.as_bool() == Some(true);
    if engine::inputs::lookup(&release.layer, "agent.enabled").is_some_and(on) {
        return Ok(true);
    }
    let installed = helm_value(cluster, "builder", "agent.enabled").await?;
    if !installed.as_ref().is_some_and(on) {
        return Ok(false);
    }
    let resource = CLUSTER_BUILDERS.resource();
    let agent = (cluster
        .find_object(&resource, None, zeabur_builder::AGENT)
        .await)
        .map_err(|e| ApiError::from(e.into_problem("ClusterBuilder agent")))?;
    Ok(agent.is_some_and(|agent| {
        (agent.metadata.annotations.as_ref())
            .and_then(|a| a.get("helm.sh/resource-policy"))
            .is_none_or(|policy| policy != "keep")
    }))
}

/// The write that gives the installed component `id` the settings `edit` makes of those of chart
/// release `release`, as the components page writes them; `None` when they are the same. It
/// installs and upgrades nothing.
///
/// # Errors
///
/// The refusal of anyone but a cluster administrator, and what `edit` refuses.
pub(super) async fn component_settings(
    state: &AppState,
    cluster: &dyn Cluster,
    id: &str,
    release: &str,
    edit: impl FnOnce(Map<String, ChartValue>) -> Result<Map<String, ChartValue>, ApiError>,
) -> Result<Option<ClusterWrite>, ApiError> {
    require_admin(cluster, WHAT, WHY).await?;
    let world = World::read(state, cluster).await?;
    let mut request = ComponentRequest {
        action: ComponentAction::Install,
        values: Values::new(),
        settings_versions: BTreeMap::new(),
        take_over: Vec::new(),
    };
    let now = world.plan(cluster, id, &request, None).await?;
    let unknown = || {
        ApiError::from(Problem::new(
            Kind::Invalid,
            format!("The catalog has no chart release {release} of {id}."),
        ))
    };
    let settings = (now.view.releases.iter())
        .find(|s| s.component == id && s.release == release)
        .ok_or_else(unknown)?;
    let layer = edit(settings.layer.clone())?;
    if layer == settings.layer {
        return Ok(None);
    }
    request
        .settings_versions
        .insert(format!("{id}/{release}"), settings.settings_version.clone());
    request
        .values
        .entry(id.to_owned())
        .or_default()
        .releases
        .insert(release.to_owned(), layer);
    let Planned {
        mut plan, reads, ..
    } = world.plan(cluster, id, &request, None).await?;
    settings::guard(&mut plan, &reads);
    let write = (plan.steps.into_iter())
        .filter(|s| s.component == id && s.release == release)
        .flat_map(|s| s.writes)
        .find(|w| w.op == Op::ApplySettings)
        .ok_or_else(unknown)?;
    let place = write.place.as_ref().ok_or_else(unknown)?;
    let at = target(&place.resource, place.namespace.as_deref(), &place.name);
    let before = read(cluster, &at).await?.map(|object| json!(object));
    let after = json!(write.object);
    Ok(Some(ClusterWrite::new(
        WriteTarget {
            api_version: at.api_version,
            kind: at.kind,
            plural: at.plural,
            namespace: at.namespace,
            name: at.name,
        },
        zeabur_plan::Write::Apply {
            uid: write.object.metadata.uid.clone(),
            body: after.clone(),
            field_manager: zeabur_plan::FieldManager::Settings,
            take: Vec::new(),
        },
        before.as_ref(),
        Some(&after),
    )))
}

/// The value at `path` that helm-controller gives Helm for release `name`. The `HelmChartConfig`
/// goes over the `HelmChart`, and `spec.values` over the YAML of `spec.valuesContent`. An early
/// v0.3 kept a person's settings in the `HelmChart`.
pub(super) async fn helm_value(
    cluster: &dyn Cluster,
    name: &str,
    path: &str,
) -> Result<Option<ChartValue>, ApiError> {
    let namespace = Some(engine::objects::CHART_NAMESPACE);
    let unread = |kind: &str, plural: &str, e| {
        let read = crate::error::get_read("helm.cattle.io", plural, namespace, name);
        crate::error::read_problem(e, &format!("{kind} {name}"), read)
    };
    let config = cluster
        .find::<HelmChartConfig>(namespace, name)
        .await
        .map_err(|e| unread("HelmChartConfig", "helmchartconfigs", e))?;
    let chart = cluster
        .find::<HelmChart>(namespace, name)
        .await
        .map_err(|e| unread("HelmChart", "helmcharts", e))?;
    let layers = [
        config.map(|c| (c.spec.values, c.spec.values_content)),
        chart.map(|c| (c.spec.values, c.spec.values_content)),
    ];
    Ok(layers
        .into_iter()
        .flatten()
        .flat_map(|(values, yaml)| [values, yaml.and_then(|y| serde_saphyr::from_str(&y).ok())])
        .flatten()
        .find_map(|values: ChartValue| engine::inputs::lookup(values.as_object()?, path).cloned()))
}

/// The fields other managers own with other values at the places that the pending steps of
/// `plan` apply as Zeabur, from a dry run of each unforced apply of an object that exists.
async fn conflicts_of(cluster: &dyn Cluster, plan: &Plan) -> Result<Conflicts, ApiError> {
    let mut found = Vec::new();
    let pending = plan
        .steps
        .iter()
        .filter(|s| s.progress == Progress::Pending);
    for write in pending.flat_map(|s| &s.writes) {
        let (Op::Apply { .. }, Some(place)) = (&write.op, &write.place) else {
            continue;
        };
        let target = target(&place.resource, place.namespace.as_deref(), &place.name);
        let Some(now) = read(cluster, &target).await? else {
            continue;
        };
        let conflicts =
            conflicts(cluster, &target, FIELD_MANAGER, &write.object, Some(&now)).await?;
        if !conflicts.is_empty() {
            found.push((place.clone(), conflicts));
        }
    }
    Ok(found)
}

/// The operator uses this chart value for every store without an explicit image.
fn dragonfly_image(chart: &HelmChart) -> Option<String> {
    #[derive(Deserialize)]
    struct Values {
        #[serde(rename = "dragonflyImage")]
        image: String,
    }
    let values: Values = serde_saphyr::from_str(chart.spec.values_content.as_deref()?).ok()?;
    Some(values.image)
}

async fn dragonfly_restarts(
    cluster: &dyn Cluster,
    place: &Place,
    write: &Write,
) -> Result<Vec<RestartingDatabase>, ApiError> {
    use zeabur_modules::dragonfly::STORES;
    use zeabur_modules::dragonfly::crd::Dragonfly;
    let Ok(next) = try_parsed::<HelmChart>(&write.object) else {
        return Ok(Vec::new());
    };
    let target = target(&place.resource, place.namespace.as_deref(), &place.name);
    let Some(found) = read(cluster, &target).await? else {
        return Ok(Vec::new());
    };
    let Ok(now) = try_parsed::<HelmChart>(&found) else {
        return Ok(Vec::new());
    };
    if dragonfly_image(&now) == dragonfly_image(&next) {
        return Ok(Vec::new());
    }
    let stores = cluster
        .list_objects(&STORES.resource(), None)
        .await
        .map_err(|e| ApiError::from(e.into_problem("Dragonfly databases")))?
        .unwrap_or_default();
    let stores =
        try_parsed_all::<Dragonfly>(&stores).map_err(|e| read_failed(e, "Dragonfly databases"))?;
    let mut databases: Vec<_> = stores
        .into_iter()
        .filter_map(|store| {
            if store
                .spec
                .image
                .as_deref()
                .is_some_and(|image| !image.is_empty())
            {
                return None;
            }
            Some(RestartingDatabase {
                namespace: store.metadata.namespace?,
                name: store.metadata.name?,
                members: store.spec.replicas,
            })
        })
        .collect();
    databases.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(databases)
}

/// Changes to a Dragonfly operator default or a PostgreSQL image catalog roll the
/// databases following that image. Databases with explicit images stay pinned. A database that
/// does not read fails the plan, which could not say whether it restarts.
async fn restarts(cluster: &dyn Cluster, plan: &Plan) -> Result<Vec<ComponentWarning>, ApiError> {
    let mut warnings = Vec::new();
    let mut clusters: Option<Vec<cnpg::Cluster>> = None;
    for step in &plan.steps {
        for write in &step.writes {
            let Some(place) = &write.place else {
                continue;
            };
            if matches!(write.op, Op::Delete(_)) {
                continue;
            }
            if step.component == zeabur_modules::dragonfly::MODULE.id
                && kind(&write.object) == HelmChart::KIND
            {
                let databases = dragonfly_restarts(cluster, place, write).await?;
                if !databases.is_empty() {
                    warnings.push(ComponentWarning::Restarts {
                        component: step.component.clone(),
                        databases,
                    });
                }
                continue;
            }
            if resource_ref(&place.resource) != CLUSTER_IMAGE_CATALOGS.resource() {
                continue;
            }
            let Ok(next) = try_parsed::<ClusterImageCatalog>(&write.object) else {
                continue;
            };
            let target = target(&place.resource, place.namespace.as_deref(), &place.name);
            let Some(found) = read(cluster, &target).await? else {
                continue;
            };
            let Ok(now) = try_parsed::<ClusterImageCatalog>(&found) else {
                continue;
            };
            if now.spec == next.spec {
                continue;
            }
            let listed = match clusters.take() {
                Some(listed) => listed,
                None => cluster
                    .list_objects(&CLUSTERS.resource(), None)
                    .await
                    .and_then(|found| try_parsed_all(&found.unwrap_or_default()))
                    .map_err(|e| read_failed(e, "PostgreSQL clusters"))?,
            };
            let databases = rollouts(&place.name, &now.spec, &next.spec, &listed);
            clusters = Some(listed);
            if !databases.is_empty() {
                warnings.push(ComponentWarning::Restarts {
                    component: step.component.clone(),
                    databases: databases.into_iter().map(Into::into).collect(),
                });
            }
        }
    }
    Ok(warnings)
}

/// The id of `step`: its component and release, numbered from the second time a plan has them. A
/// release that others add values to is written before and after them.
fn step_id(step: &StepPlan, earlier: &[StepPlan]) -> String {
    let same = |s: &&StepPlan| s.component == step.component && s.release == step.release;
    let id = format!("{}/{}", step.component, step.release);
    match earlier.iter().filter(same).count() {
        0 => id,
        n => format!("{id}/{}", n + 1),
    }
}

/// A step as the plan shows it. A pending step fails while other managers own fields it writes
/// that the request does not take over.
fn step_view(id: String, step: &StepPlan, conflicts: &Conflicts, taken: &[Place]) -> ComponentStep {
    let mut refused = None;
    let writes = step
        .writes
        .iter()
        .map(|write| {
            let mut view = write_view(write);
            if let Some(place) = &write.place
                && let Some((_, found)) = conflicts.iter().find(|(p, _)| p == place)
            {
                view.take_over = taken.contains(place);
                if !view.take_over {
                    refused.get_or_insert_with(|| conflict_message(place, found));
                }
                view.conflicts.clone_from(found);
            }
            view
        })
        .collect();
    let (state, message) = refused.map_or_else(
        || state_of(&step.progress),
        |message| (StepState::Failed, Some(message)),
    );
    ComponentStep {
        id,
        component: step.component.clone(),
        release: step.release.clone(),
        state,
        message,
        waits_for: awaited(&step.progress),
        writes,
        chart: None,
    }
}

fn release_namespace<'a>(chart: &'a HelmChart, namespace: &'a str) -> &'a str {
    chart
        .spec
        .target_namespace
        .as_deref()
        .filter(|n| !n.is_empty())
        .unwrap_or(namespace)
}

/// Detection also calls a failed release "running". Check only the charts Zeabur wrote.
pub(super) async fn unfinished(
    cluster: &dyn Cluster,
    written: BTreeMap<String, String>,
) -> BTreeSet<String> {
    let ns = Some(engine::objects::CHART_NAMESPACE);
    let secrets = ResourceRef::of::<Secret>();
    let (Ok(charts), Ok(jobs), Ok(records)) = futures_util::join!(
        cluster.list::<HelmChart>(ns),
        cluster.list::<Job>(ns),
        cluster.list_labelled(&secrets, None, "owner", "helm")
    ) else {
        return written.into_values().collect();
    };
    let mut pending = BTreeSet::new();
    for chart in charts {
        let Some(name) = chart.metadata.name.as_deref() else {
            continue;
        };
        let namespace = engine::objects::CHART_NAMESPACE;
        let Some(id) = written.get(&format!("{namespace}/{name}")) else {
            continue;
        };
        let target = release_namespace(&chart, namespace);
        let job = chart
            .status
            .as_ref()
            .and_then(|s| s.job_name.as_ref())
            .and_then(|n| jobs.iter().find(|j| j.metadata.name.as_ref() == Some(n)));
        if job.is_none_or(|j| readiness::job(j).reason != readiness::Reason::JobComplete)
            || latest(name, target, &records).is_none_or(|r| r.status != "deployed")
        {
            pending.insert(id.clone());
        }
    }
    pending
}

/// The [`ChartState`] of the chart a step writes, or of the chart a `HelmChartConfig` of the step
/// changes; `None` when the step has neither or the chart is gone. helm-controller runs the Job in
/// the chart's namespace and finds the release by the chart's name, in `spec.targetNamespace` or
/// else the chart's namespace [helm-controller-chart].
///
/// [helm-controller-chart]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/controllers/chart/chart.go#L705-L712
async fn chart_of(
    cluster: &dyn Cluster,
    step: &StepPlan,
) -> Result<Option<(ChartState, Observation)>, ApiError> {
    let Some((namespace, name)) = step
        .writes
        .iter()
        .filter(|w| [HelmChart::KIND, HelmChartConfig::KIND].contains(&kind(&w.object)))
        .find_map(|w| Some((w.namespace.as_deref()?, w.object.metadata.name.as_deref()?)))
    else {
        return Ok(None);
    };
    let Some(chart) = cluster
        .find::<HelmChart>(Some(namespace), name)
        .await
        .map_err(|e| {
            crate::error::read_problem(
                e,
                &format!("HelmChart {name}"),
                ResourceRef::of::<HelmChart>().got(Some(namespace), name),
            )
        })?
    else {
        return Ok(None);
    };
    let target = release_namespace(&chart, namespace);
    let mut evidence = Observation {
        release: format!("{target}/{name}"),
        ..Observation::default()
    };
    let job = match chart.status.as_ref().and_then(|s| s.job_name.as_deref()) {
        Some(job) => {
            evidence.job = Some(Awaited {
                kind: "Job".to_owned(),
                namespace: Some(namespace.to_owned()),
                name: Some(job.to_owned()),
                reason: None,
            });
            cluster
                .find::<Job>(Some(namespace), job)
                .await
                .unwrap_or_else(|_| {
                    evidence.unreadable.push(Evidence::Job);
                    None
                })
        }
        None => None,
    };
    evidence.expected = job
        .as_ref()
        .filter(|j| readiness::job(j).reason == readiness::Reason::JobRunning)
        .and_then(|j| progress::helm_env(j, "EXPECTED_RELEASE_REVISION"))
        .and_then(|s| s.parse().ok());
    let records = cluster
        .list_labelled(&ResourceRef::of::<Secret>(), Some(target), "owner", "helm")
        .await
        .unwrap_or_else(|_| {
            evidence.unreadable.push(Evidence::Release);
            Vec::new()
        });
    let mut state = chart_state(name, target, job.as_ref(), &records);
    let failed = state.release.as_ref().is_some_and(|r| r.status == "failed");
    evidence.unconfirmed = step.progress == Progress::Ready
        && (job.is_none()
            || state
                .release
                .as_ref()
                .is_none_or(|r| r.status != "deployed"));
    if failed {
        evidence.policy = policy_of(cluster, namespace, name, &chart, job.as_ref()).await;
    }
    if failed || matches!(step.progress, Progress::Failed(_)) {
        match cluster.namespace_workloads(target).await {
            Ok(workloads) => workload_state(&mut state, name, target, &workloads),
            Err(_) => evidence.unreadable.push(Evidence::Workloads),
        }
    }
    if let (Some(job), Some(view)) = (&job, &mut state.job)
        && (readiness::job(job).status == ReadyStatus::Failed
            || failed && matches!(step.progress, Progress::Failed(_)))
    {
        let cause = installer_cause(cluster, namespace, job, &mut evidence.unreadable).await;
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "new catalog causes fall back to the generic diagnosis"
        )]
        let failure = match cause {
            Cause::FieldConflict => ChartJobFailure::FieldConflict,
            Cause::Timeout => ChartJobFailure::Timeout,
            Cause::ChartNotFound => ChartJobFailure::ChartNotFound,
            Cause::ImagePull => ChartJobFailure::ImagePull,
            Cause::Gone => ChartJobFailure::Gone,
            Cause::Unreadable => ChartJobFailure::Unreadable,
            _ => ChartJobFailure::Other,
        };
        view.failure = Some(failure);
    }
    Ok(Some((state, evidence)))
}

async fn policy_of(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
    chart: &HelmChart,
    job: Option<&Job>,
) -> Option<engine::objects::FailurePolicy> {
    use engine::objects::FailurePolicy;
    use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfigFailurePolicy as Config;
    use zeabur_kube::helm_controller::helmcharts::HelmChartFailurePolicy as Chart;
    if let Some(policy) = job.and_then(|j| progress::helm_env(j, "FAILURE_POLICY")) {
        return match policy {
            "retry" => Some(FailurePolicy::Retry),
            "abort" => Some(FailurePolicy::Abort),
            _ => None,
        };
    }
    if let Some(config) = cluster
        .find::<HelmChartConfig>(Some(namespace), name)
        .await
        .ok()?
    {
        return match config.spec.failure_policy {
            Some(Config::Retry) => Some(FailurePolicy::Retry),
            Some(Config::Abort) => Some(FailurePolicy::Abort),
            _ => None,
        };
    }
    match chart.spec.failure_policy {
        Some(Chart::Retry) => Some(FailurePolicy::Retry),
        Some(Chart::Abort) => Some(FailurePolicy::Abort),
        _ => None,
    }
}

/// A replacement Job can reuse a name while the previous Job's Pods still exist.
/// Keep only a category, even when kube-apiserver refuses the log read.
async fn installer_cause(
    cluster: &dyn Cluster,
    namespace: &str,
    job: &Job,
    unreadable: &mut Vec<Evidence>,
) -> Cause {
    let Some(uid) = job.metadata.uid.as_deref() else {
        return Cause::Unreadable;
    };
    let Ok(mut pods) = cluster.list::<Pod>(Some(namespace)).await else {
        unreadable.push(Evidence::Pods);
        return Cause::Unreadable;
    };
    pods.retain(|p| {
        zeabur_graph::controller_of(&p.metadata).is_some_and(|r| r.kind == "Job" && r.uid == uid)
    });
    let pod = job_failure::newest(&pods);
    let log = match pod
        .filter(|p| !job_failure::image_pull_failed(p))
        .and_then(|p| p.metadata.name.as_deref())
    {
        Some(name) => cluster
            .pod_logs(
                namespace,
                name,
                &LogOptions {
                    container: Some("helm".to_owned()),
                    tail_lines: Some(100),
                    limit_bytes: Some(16 * 1024),
                    ..LogOptions::default()
                },
            )
            .await
            .inspect_err(|_| unreadable.push(Evidence::Log))
            .ok(),
        None => None,
    };
    job_failure::decide(pod, log.as_deref())
}

fn read_failed(error: ClusterError, what: &str) -> ApiError {
    ApiError::from(error.into_problem(what))
}

/// Other classes can use the drivers of the same release.
pub(crate) async fn local_path_drivers<'a>(
    state: &AppState,
    classes: &'a [StorageClass],
) -> BTreeSet<&'a str> {
    if !classes.iter().any(|c| {
        c.metadata
            .annotations
            .as_ref()
            .is_some_and(|a| a.contains_key(HELM_RELEASE_NAME_ANNOTATION))
    }) {
        return BTreeSet::new();
    }
    let catalog = super::catalog::current(state).await;
    let Some(file) = catalog
        .snapshot
        .as_ref()
        .and_then(|s| s.components.get("local-path-provisioner"))
    else {
        return BTreeSet::new();
    };
    classes
        .iter()
        .filter(|class| {
            file.declaration
                .releases
                .iter()
                .filter_map(Release::helm)
                .any(|r| release_owns(&class.metadata, r.helm_name(), &r.namespace))
        })
        .map(|class| class.provisioner.as_str())
        .collect()
}

fn release_owns(meta: &ObjectMeta, name: &str, namespace: &str) -> bool {
    let annotation = |key| meta.annotations.as_ref().and_then(|a| a.get(key));
    annotation(HELM_RELEASE_NAME_ANNOTATION).is_some_and(|n| n == name)
        && annotation(HELM_RELEASE_NAMESPACE_ANNOTATION).is_some_and(|n| n == namespace)
}

/// The [`ChartState`] of release `name` in `namespace`, from the chart's Job, the metadata of the
/// Helm release Secrets in `namespace` and its workloads.
fn latest(name: &str, namespace: &str, records: &[ObjectMeta]) -> Option<HelmRecord> {
    records
        .iter()
        .filter(|m| m.namespace.as_deref() == Some(namespace))
        .filter_map(|m| m.labels.as_ref())
        .filter(|l| l.get("name").is_some_and(|n| n == name))
        .max_by_key(|l| l.get("version").and_then(|v| v.parse::<u64>().ok()))
        .and_then(|l| {
            let at = |key: &str| {
                let seconds = l.get(key)?.parse().ok()?;
                Timestamp::from_second(seconds).ok()
            };
            Some(HelmRecord {
                revision: l.get("version")?.parse().ok()?,
                status: l.get("status")?.clone(),
                changed_at: at("modifiedAt").or_else(|| at("createdAt")),
            })
        })
}

fn chart_state(
    name: &str,
    namespace: &str,
    job: Option<&Job>,
    records: &[ObjectMeta],
) -> ChartState {
    let job = job.map(|job| ChartJob {
        name: job.metadata.name.clone().unwrap_or_default(),
        namespace: job.metadata.namespace.clone().unwrap_or_default(),
        failure: None,
        failed_at: job_failure::condition(job).1,
    });
    let release = latest(name, namespace, records);
    let failed_at = job.as_ref().and_then(|j| j.failed_at);
    let deployed_outside = release.as_ref().is_some_and(|r| {
        r.status == "deployed" && failed_at.is_some_and(|f| r.changed_at.is_some_and(|c| c > f))
    });
    ChartState {
        job,
        release,
        workloads: 0,
        ready_workloads: 0,
        deployed_outside,
    }
}

fn workload_state(
    state: &mut ChartState,
    name: &str,
    namespace: &str,
    workloads: &NamespaceObjects,
) {
    let ours = |m: &ObjectMeta| release_owns(m, name, namespace);
    let ready: Vec<bool> = (workloads.deployments.iter())
        .filter(|w| ours(&w.metadata))
        .map(|w| readiness::deployment(w).status == ReadyStatus::Current)
        .chain(
            (workloads.stateful_sets.iter())
                .filter(|w| ours(&w.metadata))
                .map(|w| readiness::stateful_set(w).status == ReadyStatus::Current),
        )
        .chain(
            (workloads.daemon_sets.iter())
                .filter(|w| ours(&w.metadata))
                .map(|w| readiness::daemon_set(w).status == ReadyStatus::Current),
        )
        .collect();
    state.workloads = ready.len();
    state.ready_workloads = ready.iter().filter(|r| **r).count();
}

/// A state as the plan shows it, with why it failed.
fn state_of(progress: &Progress) -> (StepState, Option<String>) {
    match progress {
        Progress::Ready => (StepState::Ready, None),
        Progress::Failed(why) => (StepState::Failed, Some(why.clone())),
        Progress::Waiting(_) => (StepState::Waiting, None),
        Progress::Pending => (StepState::Pending, None),
    }
}

fn awaited(progress: &Progress) -> Option<Awaited> {
    match progress {
        Progress::Waiting(on) => Some(on.into()),
        Progress::Ready | Progress::Pending | Progress::Failed(_) => None,
    }
}

/// What a step writes, as the review shows it: a Secret without its values.
#[expect(
    clippy::disallowed_methods,
    reason = "a component object of any kind, as YAML"
)]
fn write_view(write: &Write) -> ObjectWrite {
    let object = &write.object;
    let (deletes, uid) = match &write.op {
        Op::Delete(preconditions) => (true, preconditions.as_ref().and_then(|p| p.uid.clone())),
        Op::Apply { .. } | Op::ApplySettings => (false, None),
    };
    let mut shown = object.clone();
    if kind(object) == Secret::KIND {
        shown.data.as_object_mut().map(|o| o.remove("data"));
    }
    ObjectWrite {
        op: if deletes {
            WriteOp::Delete
        } else {
            WriteOp::Apply
        },
        kind: kind(object).to_owned(),
        name: object.metadata.name.clone().unwrap_or_default(),
        namespace: write.namespace.clone().filter(|n| !n.is_empty()),
        uid,
        yaml: (!deletes)
            .then(|| serde_json::to_value(&shown).ok())
            .flatten()
            .as_ref()
            .and_then(crate::writes::yaml),
        warnings: write.warnings.clone(),
        conflicts: Vec::new(),
        take_over: false,
    }
}

/// A health check as the plan shows it.
fn check_view(check: &Check) -> ComponentCheck {
    let (state, message) = state_of(&check.progress);
    ComponentCheck {
        component: check.component.clone(),
        name: check.name.clone(),
        state,
        advice: check.advice.clone(),
        message,
        waits_for: awaited(&check.progress),
        timeout_seconds: check.timeout_seconds,
    }
}

fn forms(plan: &Plan, snapshot: &Snapshot) -> BTreeMap<String, ComponentForm> {
    plan.components
        .iter()
        .filter_map(|id| {
            let file = &snapshot.components.get(id)?.declaration;
            let inputs: Vec<_> = file
                .inputs
                .iter()
                // A person may give a key that Zeabur generates otherwise.
                .filter(|i| i.generate.is_none() || i.secret_ref.is_some())
                .cloned()
                .map(Into::into)
                .collect();
            (!inputs.is_empty()).then(|| {
                (
                    id.clone(),
                    ComponentForm {
                        inputs,
                        groups: file.groups.iter().cloned().map(Into::into).collect(),
                    },
                )
            })
        })
        .collect()
}

/// A chart release as the plan shows it.
fn release_view(
    r: &ReleaseSettings,
    settings_version: Option<SettingsVersion>,
) -> ComponentRelease {
    ComponentRelease {
        component: r.component.clone(),
        release: r.release.clone(),
        settings_version: ReleaseVersion(settings_version),
        patches: r
            .inputs
            .iter()
            .filter(|i| i.generate.is_none())
            .map(|i| {
                let patches = if r.inline {
                    vec![ComponentPatch {
                        path: vec![i.name.clone()],
                        value: ChartValue::String("$value".into()),
                    }]
                } else {
                    i.patches
                        .iter()
                        .flat_map(|p| &p.patch)
                        .filter_map(assignment)
                        .collect()
                };
                (i.name.clone(), patches)
            })
            .collect(),
        inline: r.inline,
        catalog: r.catalog.clone(),
        layer: r.layer.clone(),
        generated: r
            .inputs
            .iter()
            .filter(|i| i.generate.is_some())
            .flat_map(|i| i.values_paths().unwrap_or_default())
            .map(|p| p.join("."))
            .collect(),
        problems: (r.problems.iter())
            .map(|p| ReleaseProblem {
                at: p.at.clone(),
                detail: p.to_string(),
                summary: None,
            })
            .collect(),
        write: r.write,
    }
}

fn assignment(op: &Operation) -> Option<ComponentPatch> {
    match op {
        Operation::Add { path, value } | Operation::Replace { path, value } => {
            Some(ComponentPatch {
                path: path
                    .strip_prefix('/')?
                    .split('/')
                    .map(|key| key.replace("~1", "/").replace("~0", "~"))
                    .collect(),
                value: value.clone(),
            })
        }
        Operation::Remove { .. }
        | Operation::Move { .. }
        | Operation::Copy { .. }
        | Operation::Test { .. } => None,
    }
}

/// The keys the plan needs, without their values.
fn secrets(plan: &Plan, snapshot: &Snapshot) -> Vec<ComponentSecret> {
    plan.secrets
        .iter()
        .filter_map(|s| {
            let file = &snapshot.components.get(&s.component)?.declaration;
            let (input, _) = file.secrets().find(|(_, at)| **at == s.secret)?;
            Some(ComponentSecret {
                component: s.component.clone(),
                key: secret_key(&s.secret),
                input: input.name.clone(),
                state: s.state,
            })
        })
        .collect()
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
async fn read(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
) -> Result<Option<DynamicObject>, ApiError> {
    cluster
        .find_object(&target.resource(), target.namespace(), &target.name)
        .await
        .map_err(|e| {
            crate::error::read_problem(
                e,
                &format!("{} {}", target.kind, target.name),
                target.resource().got(target.namespace(), &target.name),
            )
        })
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn kind(object: &DynamicObject) -> &str {
    object.types.as_ref().map_or("", |t| t.kind.as_str())
}

/// The problem of a read of `what` that the engine made.
fn read_problem(error: EngineClusterError, what: &str) -> ApiError {
    ApiError::from(to_zeabur(error).into_problem(what))
}

/// How long a step waits for the webhooks of the components before it. A person waits for the
/// answer, so this is less than the 60 seconds nginx gives a request by default.
const WEBHOOKS: Duration = Duration::from_secs(45);

/// Writes the next step of `plan` and returns what kube-apiserver confirmed.
///
/// # Errors
///
/// The refusal of a missing value; else the write the step stopped at, as
/// [`zeabur_apply::run()`] answers one.
async fn apply_step(
    cluster: &dyn Cluster,
    plan: &Plan,
    reads: &settings::Versions,
) -> Result<Vec<AppliedObject>, ApiError> {
    let person = PersonCluster::new(cluster).waiting_for_webhooks(Instant::now() + WEBHOOKS);
    let stopped = match apply_next(&person, plan).await {
        Ok(applied) => return Ok(written(writes_of(plan, applied.step), &applied.written)),
        Err(ApplyError::Missing(missing)) => return Err(refusal(&missing)),
        Err(ApplyError::Stopped(stopped)) => *stopped,
    };
    let writes = writes_of(plan, Some(stopped.step));
    let failed = |write: &Write| write.place.as_ref() == Some(&stopped.place);
    let confirmed = |write: &Write| {
        let place = write.place.as_ref();
        (stopped.written.iter()).position(|w| Some(&w.place) == place)
    };
    // The order the engine sent them in: what it confirmed, the write it stopped at, the rest.
    let mut sent: Vec<&Write> = writes.iter().collect();
    sent.sort_by_key(|write| match confirmed(write) {
        Some(at) => (0, at),
        None if failed(write) => (1, 0),
        None => (2, 0),
    });
    let steps = sent
        .into_iter()
        .filter_map(|write| {
            let request = request(write)?;
            Some(zeabur_apply::Step {
                shown: format!("{} {}", request.target.kind, request.target.name),
                request,
                change: None,
                owned: false,
            })
        })
        .collect::<Vec<_>>();
    let at = stopped.written.len();
    let Some(sent) = steps.get(at).map(|step| step.request.body.clone()) else {
        return Err(ApiError::from(
            to_zeabur(stopped.error).into_problem("a write"),
        ));
    };
    let mut problem = zeabur_apply::problem(
        cluster,
        &steps,
        zeabur_apply::Stopped {
            applied: written(writes, &stopped.written),
            step: at,
            dry_run: stopped.dry_run,
            sent,
            error: to_zeabur(stopped.error),
        },
    )
    .await;
    if let Some((index, write)) = writes.iter().enumerate().find(|(_, w)| failed(w)) {
        if let Some(failure) = &mut problem.failed {
            failure.step = index;
        }
        problem = settings::refusal(cluster, write, reads, problem).await;
    }
    Err(ApiError::from(problem))
}

fn writes_of(plan: &Plan, step: Option<usize>) -> &[Write] {
    step.and_then(|at| plan.steps.get(at))
        .map_or(&[], |step| &step.writes)
}

/// The `writes` of a step that kube-apiserver confirmed, as every apply answers them.
fn written(writes: &[Write], confirmed: &[EngineWritten]) -> Vec<AppliedObject> {
    let deletes = |place: &Place| {
        (writes.iter()).any(|w| w.place.as_ref() == Some(place) && matches!(w.op, Op::Delete(_)))
    };
    (confirmed.iter())
        .map(|EngineWritten { place, written }| AppliedObject {
            verb: if deletes(place) { "delete" } else { "patch" }.to_owned(),
            api_version: place.resource.api_version.clone(),
            kind: place.resource.kind.clone(),
            namespace: place.namespace.clone(),
            name: place.name.clone(),
            resource_version: written.resource_version.clone(),
            uid: written.uid.clone(),
            generation: written.generation,
        })
        .collect()
}

/// Why there is no plan, in Zeabur's words.
fn plan_problem(error: PlanError) -> ApiError {
    let conflict = |message: String| ApiError::from(Problem::new(Kind::Conflict, message));
    match error {
        PlanError::Refused(r) => refusal(&r),
        PlanError::Unreadable(error) => error.into(),
        PlanError::Cluster { what, error } => read_problem(error, &what),
        PlanError::InstalledElsewhere(id) => conflict(format!(
            "{id} is installed, and Zeabur did not install it. Zeabur does not change a \
             component it did not install."
        )),
        PlanError::Foreign { component, object } => conflict(format!(
            "{object} of {component} already exists, and Zeabur did not write it. Zeabur does \
             not change a component it did not install."
        )),
        PlanError::ReleaseElsewhere(component) => conflict(format!(
            "{component} is already installed, and not by Zeabur. Zeabur does not change a \
             component it did not install."
        )),
        PlanError::OlderCrd {
            component,
            crd,
            found,
            needed,
        } => {
            let mut problem = Problem::new(
                Kind::Conflict,
                format!(
                    "{component} needs {crd} {needed} or later, and the cluster has {found} from \
                     another installation."
                ),
            );
            problem.summary = Message::new("problem.summary.olderCrd")
                .with("component", component)
                .with("crd", crd)
                .with("found", found)
                .with("needed", needed);
            problem.fix_for_occasion(
                "Upgrade the CRD where it was installed, then review the changes again.",
                Message::new("problem.conflict.fix.olderCrd"),
            );
            ApiError::from(problem)
        }
        PlanError::StoredVersionDropped {
            component,
            crd,
            versions,
        } => {
            let versions = versions.join(", ");
            let mut problem = Problem::new(
                Kind::Conflict,
                format!(
                    "The new {crd} of {component} no longer has {versions}, and the cluster may \
                     still store objects in it."
                ),
            );
            problem.summary = Message::new("problem.summary.storedVersionDropped")
                .with("component", component)
                .with("crd", crd)
                .with("versions", versions);
            problem.fix_for_occasion(
                "Migrate the objects to a version that stays, remove the old version from the \
                 CRD's status.storedVersions, then review the changes again.",
                Message::new("problem.conflict.fix.storedVersionDropped"),
            );
            ApiError::from(problem)
        }
        PlanError::NoConfigValues => ApiError::from(Problem::new(
            Kind::Invalid,
            "This cluster's HelmChartConfig has no spec.values, which holds the values a person \
             sets. Upgrade K3s or RKE2 to a release with helm-controller v0.16.27 or later (K3s \
             or RKE2 1.33 or later), then review the plan again.",
        )),
        PlanError::NeededBy { component, needing } => needed(&needing.join(", "), &component),
        PlanError::InUse { component, users } => in_use(&component, users),
    }
}

/// The `409` for removing `id` while `users` still use it.
fn in_use(id: &str, mut users: Vec<String>) -> ApiError {
    let more = users.len().saturating_sub(5);
    users.truncate(5);
    let list = if more > 0 {
        format!("{} and {more} more", users.join(", "))
    } else {
        users.join(", ")
    };
    let mut problem = Problem::new(
        Kind::Conflict,
        format!("{list} still use {id}. Delete them first."),
    );
    problem.summary = Message::new("problem.summary.inUse")
        .with("users", users.join(", "))
        .with("more", more.to_string());
    problem.fix_for_occasion(
        "Delete them first, then remove it again.",
        Message::new("problem.conflict.fix.inUse"),
    );
    ApiError::from(problem)
}

/// The request takes over every field of `conflicts` on `target`.
fn takes_over(taken: &[TakeOver], place: &Place, conflicts: &[FieldConflict]) -> bool {
    taken
        .iter()
        .filter(|t| {
            t.kind == place.resource.kind && t.name == place.name && t.namespace == place.namespace
        })
        .any(|t| conflicts.iter().all(|c| t.fields.contains(&c.field)))
}

/// Why a step fails on the fields another manager owns.
fn conflict_message(place: &Place, conflicts: &[FieldConflict]) -> String {
    let fields: Vec<String> = conflicts
        .iter()
        .map(|c| format!("{} ({})", c.field, c.manager))
        .collect();
    format!(
        "Other field managers own fields of {} {} with other values: {}. Take the fields over \
         to write it.",
        place.resource.kind,
        place.name,
        fields.join(", "),
    )
}
/// The `409` for removing `id` while the components `needing` it are installed.
fn needed(needing: &str, id: &str) -> ApiError {
    let mut problem = Problem::new(
        Kind::Conflict,
        format!("{needing} needs {id}. Remove it first."),
    );
    problem.summary = Message::new("problem.summary.inUse")
        .with("users", needing)
        .with("more", "0");
    problem.fix_for_occasion(
        "Remove them first, then remove it again.",
        Message::new("problem.conflict.fix.removeFirst"),
    );
    ApiError::from(problem)
}

fn correct_values(release: &str) -> (String, Message) {
    (
        format!("Correct the values of {release}, then review the plan again."),
        Message::new("problem.invalid.fix.componentValue").with("input", release),
    )
}

/// The `422` for a value that Zeabur refuses though the input accepts it.
fn refused_value(release: &str, refused: &ReleaseProblem) -> ApiError {
    let mut problem = Problem::new(Kind::Invalid, refused.detail.clone());
    if let Some(summary) = &refused.summary {
        problem.summary = summary.clone();
    }
    let (fix, key) = correct_values(release);
    problem.fix_for_occasion(fix, key);
    ApiError::from(problem)
}

/// A refusal of the engine, with what to do about it in place of the kind's "correct the
/// fields".
fn refusal(refusal: &Refusal) -> ApiError {
    let mut problem = Problem::new(Kind::Invalid, refusal.to_string());
    let (fix, key) = match refusal {
        Refusal::Unsupported { .. } => (
            "Install it with Helm, Flux or Argo CD. `zeaburctl components export` prints what to apply."
                .to_owned(),
            Message::new("problem.invalid.fix.componentUnsupported"),
        ),
        Refusal::Missing { input, .. } => (
            format!("Fill in {input}, then review the plan again."),
            Message::new("problem.invalid.fix.componentValue").with("input", input),
        ),
        Refusal::Invalid { release, .. } => correct_values(release),
        Refusal::Unknown(_) | Refusal::NotHere { .. } | Refusal::NoProvider(_) => (
            "Choose a component the catalog offers on this cluster.".to_owned(),
            Message::new("problem.invalid.fix.componentElsewhere"),
        ),
        Refusal::Broken { .. } => {
            return ApiError::from(Problem::new(Kind::Internal, refusal.to_string()));
        }
    };
    problem.fix_for_occasion(fix, key);
    ApiError::from(problem)
}
