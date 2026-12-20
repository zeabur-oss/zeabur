//! Installing and removing Zeabur Catalog components, as the person.
//!
//! | Route | What it does |
//! |---|---|
//! | `POST /api/v1/cluster/components/{id}/plan` | what installing or removing the component writes, step by step, and how far each step has come; writes nothing |
//! | `POST /api/v1/cluster/components/{id}/apply` | writes the next step whose earlier steps are ready, and answers with each write's result and the plan |
//!
//! An install is the steps of [`zeabur_catalog_engine::install::install`]: each release's objects,
//! with the files of manifest releases downloaded and checked by
//! [`super::catalog::Catalog::manifests`], server-side applied with field manager `zeabur`. The
//! apply is not forced, so a field that another manager owns with another value fails the write
//! [ssa-conflicts]. The plan dry-runs the write of each object that exists and shows those fields,
//! and the step fails. The person can take the fields over: the request lists them, and the write
//! of the object is forced. A release often needs
//! the one before it (cert-manager's `ClusterIssuers` need its CRDs), so `apply` writes one step at
//! a time, with a dry run first, and the page calls it again until every step and health check is
//! ready. A component's health checks run once its steps are ready, and the next component's steps
//! wait for them. The server keeps nothing between calls, and calling `apply` again writes the same
//! objects, which changes nothing. A release with `skipIfPresent` is left out when every CRD it
//! lists exists and Zeabur did not write it.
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
//! What a person sets travels in `values`, the same in `plan` and every `apply`. The person's
//! layer of a chart release goes into the `spec.values` of the release's `HelmChartConfig`, which
//! helm-controller merges over the `HelmChart`'s values (the catalog's layer) [helm-controller].
//! Zeabur applies the layer with its own field manager, `zeabur-settings`, and the `HelmChart`
//! with `zeabur`; no write of `zeabur` names `spec.values`, so a value set with `kubectl` stays
//! [ssa]. The apply of the layer is forced: when the person saves a value at a key that `kubectl`
//! set, the person's value replaces it. kube-apiserver tracks each key of `spec.values`, so a key
//! that the person removes from the layer goes, and the other keys of its map stay. A key that
//! `kubectl` also set stays. The layer is written only when the plan changes it: a given layer, a
//! generated value, or the move of the old `catalog.zeabur.com/inputs` annotation
//! ([`zeabur_catalog::migrate`]). Secret keys go into Secrets written before the release. A later
//! plan reads both back, so an upgrade keeps them, and a generated value is never made again. A
//! removal deletes the layer's `HelmChartConfig` and leaves the Secrets. A `HelmChart`,
//! `HelmChartConfig` or Secret that holds other content than the plan's is written again. Zeabur
//! refuses to write the layer when the cluster's `HelmChartConfig` has no `spec.values`:
//! helm-controller has it from v0.16.27.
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

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;
use zeabur_catalog::api::{ComponentFile, Snapshot};
use zeabur_catalog::cluster::{PersonCluster, resource_ref, target, to_zeabur};
use zeabur_catalog::format::common::Generate;
use zeabur_catalog::format::component::Release;
use zeabur_catalog::job::{self as job_progress, JobState};
use zeabur_catalog::{InstallSource, Installation, migrate, zeabur};
use zeabur_catalog_engine as engine;
use zeabur_catalog_engine::apply::{ApplyError, apply_next};
use zeabur_catalog_engine::cluster::ClusterError as EngineClusterError;
use zeabur_catalog_engine::facts::{ClusterFacts, Facts};
use zeabur_catalog_engine::inputs::{InputState, ReleaseSettings, SecretValue, Values, secret_key};
use zeabur_catalog_engine::install::{Refusal, Warning};
use zeabur_catalog_engine::job::{ComponentJob, JobTarget, Started};
use zeabur_catalog_engine::objects::{COMPONENT, MANAGED_BY, MANAGED_BY_ZEABUR, RELEASE};
use zeabur_catalog_engine::plan::{
    Action, Check, Op, Place, Plan, PlanError, Request, StepPlan, Write, holds,
};
use zeabur_catalog_engine::pod_security::Level;
use zeabur_catalog_engine::progress::Progress;
use zeabur_catalog_engine::steps::Step;
use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfig;
use zeabur_kube::helm_controller::helmcharts::HelmChart;
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt, DynamicObject, FIELD_MANAGER, NamespaceObjects,
    ObjectTarget, ResourceRef,
};
use zeabur_model::PodSecurityLevel;
use zeabur_model::adapters::provenance::{
    HELM_RELEASE_NAME_ANNOTATION, HELM_RELEASE_NAMESPACE_ANNOTATION,
};
use zeabur_model::kernel::names::{COMPONENT_JOB_ACCOUNT, COMPONENT_JOB_NAMESPACE};
use zeabur_model::readiness::{self, Status as ReadyStatus};
use zeabur_modules::cloudnative_pg::crd::ClusterImageCatalog;
use zeabur_modules::cloudnative_pg::{CLUSTER_IMAGE_CATALOGS, CLUSTERS, Rollout, rollouts};
use zeabur_modules::try_parsed;

use super::catalog::Catalog;
use super::node_shells::require_admin;
use crate::conflicts::conflicts;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

#[expect(
    clippy::disallowed_types,
    reason = "a chart value, whose schema the chart owns"
)]
type ChartValue = Value;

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

/// What to plan.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentRequest {
    /// Install or remove.
    pub action: ComponentAction,
    /// For `apply`: the catalog release the plan was made from; `409` when Zeabur has read
    /// another since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_version: Option<String>,
    /// For an install: what the person sets, by component. Send the same to `plan` and to every
    /// `apply`. A release or Secret key left out keeps what is on the cluster.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, SettingsSchema>)]
    pub values: Values,
    /// The fields Zeabur takes over from other field managers, by object: a write whose
    /// `conflicts` are all listed is forced. Send the same to `plan` and to every `apply`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub take_over: Vec<TakeOver>,
    /// For a component Job: run it with `--force-conflicts`, so it takes
    /// over the fields its last run found other field managers own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force_conflicts: bool,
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

/// What one write of `apply` left on the cluster.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectWritten {
    /// The object's kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its namespace, for a namespaced object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// `metadata.uid` after the write; absent for a deletion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// `metadata.resourceVersion` after the write, when the cluster answered with the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_version: Option<String>,
    /// `metadata.generation` after the write, for the kinds that keep one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<i64>,
}

/// What `apply` wrote, and the plan as it is after the writes.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentApplied {
    /// The plan after the writes, as `plan` answers it.
    pub plan: ComponentPlan,
    /// Each object written, in order; empty when no step was due.
    pub written: Vec<ObjectWritten>,
}

/// One step: a release's objects.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentStep {
    /// The component.
    pub component: String,
    /// The release.
    pub release: String,
    /// How far it has come.
    pub state: StepState,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What it writes or deletes.
    pub writes: Vec<ObjectWrite>,
    /// What the cluster holds of the chart of a failed step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartState>,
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

/// A Job of helm-controller.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChartJob {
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
    pub revision: u32,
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
    /// The JSON Schema of the values a person may set: the catalog's `settings`, or for an
    /// inline release one property per input.
    #[schema(value_type = ValuesSchema)]
    pub schema: Map<String, ChartValue>,
    /// An inline release: its values are its inputs', which patch its objects, not Helm values.
    pub inline: bool,
    /// The catalog's values, which the layer goes over.
    #[schema(value_type = Object)]
    pub catalog: Map<String, ChartValue>,
    /// The person's layer: the given one, else the one on the cluster, with the values Zeabur
    /// generates.
    #[schema(value_type = Object)]
    pub layer: Map<String, ChartValue>,
    /// The dotted paths of the values this plan generates.
    pub generated: Vec<String>,
    /// How the values fail the schema, as `<path>: <what is wrong>`. `apply` refuses while one
    /// is here.
    pub problems: Vec<String>,
    /// The plan writes the layer.
    pub write: bool,
}

/// A Secret key of a component in the plan. Its value stays on the server.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentSecret {
    /// The component.
    pub component: String,
    /// The key, `namespace/name/key`, the key in `values.<component>.secrets`.
    pub key: String,
    /// What it is, in English, from the catalog.
    pub description: String,
    /// An install needs a value.
    pub required: bool,
    /// Zeabur makes a random value when none is given or kept.
    pub generated: bool,
    /// Where the plan's value comes from.
    #[schema(value_type = InputStateSchema)]
    pub state: InputState,
}

/// What installing or removing a component writes, and how far it has come.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentPlan {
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
    /// Where the component's last Job ended, when one is kept: an install deletes it and writes
    /// a new one. While it runs, the plan is refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<JobState>,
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

/// The JSON Schema of a release's values: its `properties`, and its other keywords as the catalog
/// wrote them.
#[derive(ToSchema)]
#[expect(dead_code, reason = "only its schema is used")]
struct ValuesSchema {
    /// The schema of each value, by name.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, Object>)]
    properties: (),
    /// Its other keywords.
    #[serde(flatten)]
    keywords: BTreeMap<String, ChartValue>,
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
}

/// What installing or removing component `id` writes, and how far each step has come; writes
/// nothing. `403` unless the person may do everything everywhere; `503` while Zeabur has never
/// read the catalog; `409` when the component was installed by someone else, or another
/// component needs it; `422` when Zeabur cannot install it on this cluster. A required Secret key
/// without a value is `missing` in the plan, and values that fail a release's schema are its
/// `problems`.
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
    let job = ended_job(cluster.as_ref(), &id).await?;
    let Planned { mut view, plan } = world.plan(cluster.as_ref(), &id, &request).await?;
    if request.action == ComponentAction::Remove && !plan.ours {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!("Zeabur did not install {id}, so it does not remove it."),
        )));
    }
    view.job = job;
    Ok(Json(view))
}

/// Writes the next step of the plan whose earlier steps are ready, dry run first, and answers with
/// each write's result and the plan after it. `409` when Zeabur has read another catalog release
/// than the plan's; `422` while a required Secret key has no value or a release's values fail its
/// schema.
#[utoipa::path(post, path = "/api/v1/cluster/components/{id}/apply", tag = "cluster",
    operation_id = "applyComponent", request_body = ComponentRequest,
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
    Json(request): Json<ComponentRequest>,
) -> Result<Json<ComponentApplied>, ApiError> {
    require_admin(cluster.as_ref(), WHAT, WHY).await?;
    let world = World::read(&state, cluster.as_ref()).await?;
    let version = &world.snapshot.index.catalog.version;
    if request.catalog_version.as_deref() != Some(version.as_str()) {
        return Err(ApiError::from(Problem::new(
            Kind::Changed,
            format!("Zeabur now reads Zeabur Catalog {version}. Review the plan again."),
        )));
    }
    // Nothing writes a component while its Job runs, whatever the plan saw before.
    ended_job(cluster.as_ref(), &id).await?;
    // A catalog built without the Job image (a development build) still installs step by step.
    if let Some(image) = world.snapshot.index.catalog.job_image.as_deref() {
        return match request.action {
            ComponentAction::Install => {
                start_jobs(&state, &world, cluster.as_ref(), &id, &request, image).await
            }
            ComponentAction::Remove => {
                start_removal(&world, cluster.as_ref(), &id, &request, image).await
            }
        };
    }
    let Planned { view, plan } = world.plan(cluster.as_ref(), &id, &request).await?;
    if let Some(missing) = &plan.missing {
        return Err(refusal(missing));
    }
    // A step fails in the view, and stays pending in the engine's plan, while other managers own
    // fields it writes that the request does not take over.
    let next = view.steps.iter().find(|s| s.state != StepState::Ready);
    if next.is_none_or(|s| s.state == StepState::Failed) {
        return Ok(Json(ComponentApplied {
            plan: view,
            written: Vec::new(),
        }));
    }
    let installs = next.is_some_and(|s| completes_install(&request, &view, s));
    let applied = apply_next(&PersonCluster(cluster.as_ref()), &plan)
        .await
        .map_err(write_problem)?;
    if installs
        && applied.step.is_some()
        && let Some((listed, _)) = world.snapshot.components.get_key_value(&id)
    {
        let installed = zeabur_telemetry::Feature::ComponentInstalled(listed.clone());
        crate::used::tell(&state, installed);
    }
    let written = applied
        .written
        .into_iter()
        .map(|w| ObjectWritten {
            kind: w.place.resource.kind,
            name: w.place.name,
            namespace: w.place.namespace,
            uid: w.written.uid,
            resource_version: w.written.resource_version,
            generation: w.written.generation,
        })
        .collect();
    let plan = world.plan(cluster.as_ref(), &id, &request).await?.view;
    Ok(Json(ComponentApplied { plan, written }))
}

/// Writes the Job of each component the install needs, with the objects each reads, and answers
/// with the plan after them. A Job that still runs is left as it is. Each Job waits for the Jobs
/// of the components before it, so they all start at once.
async fn start_jobs(
    state: &AppState,
    world: &World,
    cluster: &dyn Cluster,
    id: &str,
    request: &ComponentRequest,
    image: &str,
) -> Result<Json<ComponentApplied>, ApiError> {
    let target = JobTarget {
        namespace: COMPONENT_JOB_NAMESPACE,
        service_account: COMPONENT_JOB_ACCOUNT,
        image,
    };
    let jobs = world.jobs(cluster, id, request, &target).await?;
    let person = PersonCluster(cluster);
    let mut written = Vec::new();
    for job in &jobs {
        let force = request.force_conflicts && job.component == id;
        let started = engine::job::start(&person, job, force)
            .await
            .map_err(|e| read_problem(e, &format!("the Job of {}", job.component)))?;
        if let Started::Written(w) = started {
            written.push(ObjectWritten {
                kind: Job::KIND.to_owned(),
                name: job.job.metadata.name.clone().unwrap_or_default(),
                namespace: Some(COMPONENT_JOB_NAMESPACE.to_owned()),
                uid: w.uid,
                resource_version: w.resource_version,
                generation: w.generation,
            });
        }
    }
    if !written.is_empty()
        && let Some((listed, _)) = world.snapshot.components.get_key_value(id)
    {
        let installed = zeabur_telemetry::Feature::ComponentInstalled(listed.clone());
        crate::used::tell(state, installed);
    }
    let mut plan = world.plan(cluster, id, request).await?.view;
    plan.job = Some(JobState::Running);
    Ok(Json(ComponentApplied { plan, written }))
}

/// Writes the Job that removes `id`, and answers with the removal plan after it. The Job upgrades
/// the components `id` added to without its values, removes its releases in reverse order and
/// then deletes its values Secrets.
async fn start_removal(
    world: &World,
    cluster: &dyn Cluster,
    id: &str,
    request: &ComponentRequest,
    image: &str,
) -> Result<Json<ComponentApplied>, ApiError> {
    let target = JobTarget {
        namespace: COMPONENT_JOB_NAMESPACE,
        service_account: COMPONENT_JOB_ACCOUNT,
        image,
    };
    let job = world.removal_job(cluster, id, request, &target).await?;
    let started = engine::job::start(&PersonCluster(cluster), &job, request.force_conflicts)
        .await
        .map_err(|e| read_problem(e, &format!("the Job of {id}")))?;
    let written = match started {
        Started::Written(w) => vec![ObjectWritten {
            kind: Job::KIND.to_owned(),
            name: job.job.metadata.name.clone().unwrap_or_default(),
            namespace: Some(COMPONENT_JOB_NAMESPACE.to_owned()),
            uid: w.uid,
            resource_version: w.resource_version,
            generation: w.generation,
        }],
        Started::Running => Vec::new(),
    };
    let mut plan = world.plan(cluster, id, request).await?.view;
    plan.job = Some(JobState::Running);
    Ok(Json(ComponentApplied { plan, written }))
}

/// Where the last Job of component `id` ended, when one is kept; `409` while it runs, since
/// kube-apiserver keeps one Job of a name and Helm one operation of a release at a time.
async fn ended_job(cluster: &dyn Cluster, id: &str) -> Result<Option<JobState>, ApiError> {
    let name = engine::job::job_name(id);
    let jobs = cluster
        .list::<Job>(Some(COMPONENT_JOB_NAMESPACE))
        .await
        .map_err(|e| ApiError::from(e.into_problem("the component Jobs")))?;
    let state = jobs
        .iter()
        .find(|j| j.metadata.name.as_deref() == Some(name.as_str()))
        .map(|j| job_progress::state_of(j).0);
    if state == Some(JobState::Running) {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!("The Job of {id} still runs. Wait until it ends, then review the plan again."),
        )));
    }
    Ok(state)
}

/// The `HelmChart`s the engine wrote for component `id`, by release name. The component's Job
/// adopts their releases and deletes them.
pub(crate) fn helm_charts(facts: &ClusterFacts, id: &str) -> Vec<String> {
    facts
        .k3s_helm_chart_labels
        .values()
        .filter(|labels| {
            labels.get(MANAGED_BY).map(String::as_str) == Some(MANAGED_BY_ZEABUR)
                && labels.get(COMPONENT).map(String::as_str) == Some(id)
        })
        .filter_map(|labels| labels.get(RELEASE).cloned())
        .collect()
}

/// Whether Zeabur plans a component installed as `source`: one it installed, or one that no tool
/// it knows manages. It refuses the others.
pub(crate) const fn plans(source: InstallSource) -> bool {
    matches!(source, InstallSource::Zeabur | InstallSource::Other)
}

/// The inline releases of a component Zeabur installed that it has not started: none of their
/// objects exist. A component installed before the catalog added such a release lacks it until
/// its plan is applied again.
#[expect(clippy::disallowed_types, reason = "component objects of any kind")]
pub(crate) async fn inline_unstarted(
    cluster: &dyn Cluster,
    file: &ComponentFile,
    facts: &Facts,
) -> Result<Vec<String>, ApiError> {
    let releases = file
        .declaration
        .releases
        .iter()
        .filter_map(|r| match r {
            Release::Inline(inline) => Some(inline),
            Release::Helm(_) | Release::Manifest(_) | Release::Unknown => None,
        })
        .filter(|r| {
            r.skip_if_present.is_empty()
                || !r
                    .skip_if_present
                    .iter()
                    .all(|crd| facts.cluster.crds.contains(crd))
        })
        .map(|r| {
            serde_saphyr::from_multiple::<Option<DynamicObject>>(&r.manifests)
                .map(|objects| (r, objects.into_iter().flatten().collect::<Vec<_>>()))
                .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))
        })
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
            let group = types.api_version.rsplit_once('/').map_or("", |(g, _)| g);
            let Some(resource) = facts
                .served
                .iter()
                .find(|r| r.group == group && r.kind == types.kind)
            else {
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
}

impl World {
    async fn read(state: &AppState, cluster: &dyn Cluster) -> Result<Self, ApiError> {
        let current = super::catalog::current(state).await;
        let snapshot = current.snapshot.ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::Unavailable,
                format!(
                    "Zeabur cannot reach Zeabur Catalog at {}: {}",
                    state.catalog.url(),
                    current.error.unwrap_or_default()
                ),
            ))
        })?;
        let facts = engine::facts::facts(&PersonCluster(cluster))
            .await
            .map_err(|e| read_problem(e, "the cluster's installed components"))?;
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
        })
    }

    /// The Jobs of the install `request` of `id`, one per component it needs, in order.
    async fn jobs(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        request: &ComponentRequest,
        target: &JobTarget<'_>,
    ) -> Result<Vec<ComponentJob>, ApiError> {
        let world = engine::plan::World::new(
            &self.snapshot,
            &self.facts,
            &self.labels,
            &self.extra,
            &moved,
            self.now,
        );
        let downloads = world.downloads(Action::Install, id).map_err(plan_problem)?;
        let manifests = self.catalog.manifests(downloads).await?;
        let asked = Request {
            action: Action::Install,
            component: id,
            given: &request.values,
            manifests: &manifests,
            take_over: &[],
        };
        world
            .component_jobs(
                &PersonCluster(cluster),
                &asked,
                target,
                &mut zeabur::fill_random,
            )
            .await
            .map_err(plan_problem)
    }

    /// The Job that removes `id`. Refused while another installed component needs it.
    async fn removal_job(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        request: &ComponentRequest,
        target: &JobTarget<'_>,
    ) -> Result<ComponentJob, ApiError> {
        let world = engine::plan::World::new(
            &self.snapshot,
            &self.facts,
            &self.labels,
            &self.extra,
            &moved,
            self.now,
        );
        let downloads = world.downloads(Action::Remove, id).map_err(plan_problem)?;
        let manifests = self.catalog.manifests(downloads).await?;
        let asked = Request {
            action: Action::Remove,
            component: id,
            given: &request.values,
            manifests: &manifests,
            take_over: &[],
        };
        world
            .component_removal_job(&PersonCluster(cluster), &asked, target)
            .await
            .map_err(plan_problem)
    }

    /// The plan of `request` for `id`. The write of each object another manager owns fields of
    /// is dry-run unforced first; the request takes the fields over, or the step fails.
    async fn plan(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        request: &ComponentRequest,
    ) -> Result<Planned, ApiError> {
        let world = engine::plan::World::new(
            &self.snapshot,
            &self.facts,
            &self.labels,
            &self.extra,
            &moved,
            self.now,
        );
        let action = match request.action {
            ComponentAction::Install => Action::Install,
            ComponentAction::Remove => Action::Remove,
        };
        let downloads = world.downloads(action, id).map_err(plan_problem)?;
        let manifests = self.catalog.manifests(downloads).await?;
        let person = PersonCluster(cluster);
        let mut asked = Request {
            action,
            component: id,
            given: &request.values,
            manifests: &manifests,
            take_over: &[],
        };
        let mut random = zeabur::fill_random;
        let mut plan = world
            .plan(&person, &asked, &mut random)
            .await
            .map_err(plan_problem)?;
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
                .map_err(plan_problem)?;
        }
        let mut warnings: Vec<ComponentWarning> = plan
            .warnings
            .iter()
            .cloned()
            .map(ComponentWarning::from)
            .collect();
        if action == Action::Install {
            warnings.extend(restarts(cluster, &plan).await?);
        }
        let mut view = ComponentPlan {
            action: request.action,
            catalog_version: self.snapshot.index.catalog.version.clone(),
            components: plan.components.clone(),
            steps: plan
                .steps
                .iter()
                .map(|s| step_view(s, &conflicts, &taken))
                .collect(),
            checks: plan.checks.iter().map(check_view).collect(),
            warnings,
            releases: plan.settings.iter().map(release_view).collect(),
            secrets: plan.secrets.iter().map(secret_view).collect(),
            leftovers: plan.leftovers.clone(),
            // An install through the Job is done once no component of it runs on a HelmChart.
            done: plan.done
                && (action == Action::Remove
                    || self.snapshot.index.catalog.job_image.is_none()
                    || plan
                        .components
                        .iter()
                        .all(|c| helm_charts(&self.facts.cluster, c).is_empty())),
            job: None,
        };
        for (step, shown) in plan.steps.iter().zip(&mut view.steps) {
            if matches!(step.progress, Progress::Failed(_)) {
                shown.chart = chart_of(cluster, step).await?;
            }
        }
        Ok(Planned { view, plan })
    }
}

/// Moves the values an earlier Zeabur kept in the `catalog.zeabur.com/inputs` annotation of a
/// `HelmChart` into the person's layer ([`migrate`]).
#[expect(clippy::disallowed_types, reason = "chart values of any chart's shape")]
fn moved(
    file: &ComponentFile,
    release: &str,
    chart: &ObjectMeta,
    layer: &Map<String, Value>,
) -> Option<Map<String, Value>> {
    let annotation = chart.annotations.as_ref()?.get(migrate::INPUTS)?;
    Some(migrate::layer(file, release, annotation, layer.clone()))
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
    let mut databases: Vec<_> = stores
        .iter()
        .filter_map(|object| {
            let store = try_parsed::<Dragonfly>(object).ok()?;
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
/// databases following that image. Databases with explicit images stay pinned.
#[expect(clippy::disallowed_types, reason = "component objects of any kind")]
async fn restarts(cluster: &dyn Cluster, plan: &Plan) -> Result<Vec<ComponentWarning>, ApiError> {
    let mut warnings = Vec::new();
    let mut clusters: Option<Vec<DynamicObject>> = None;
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
                    .map_err(|e| ApiError::from(e.into_problem("PostgreSQL clusters")))?
                    .unwrap_or_default(),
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

/// A step as the plan shows it. A pending step fails while other managers own fields it writes
/// that the request does not take over.
fn step_view(step: &StepPlan, conflicts: &Conflicts, taken: &[Place]) -> ComponentStep {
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
        component: step.component.clone(),
        release: step.release.clone(),
        state,
        message,
        writes,
        chart: None,
    }
}

/// The [`ChartState`] of the chart a step writes, or of the chart a `HelmChartConfig` of the step
/// changes; `None` when the step has neither or the chart is gone. helm-controller runs the Job in
/// the chart's namespace and finds the release by the chart's name, in `spec.targetNamespace` or
/// else the chart's namespace [helm-controller-chart].
///
/// [helm-controller-chart]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/controllers/chart/chart.go#L705-L712
async fn chart_of(cluster: &dyn Cluster, step: &StepPlan) -> Result<Option<ChartState>, ApiError> {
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
        .map_err(|e| read_failed(e, &format!("HelmChart {name}")))?
    else {
        return Ok(None);
    };
    let job = match chart.status.as_ref().and_then(|s| s.job_name.as_deref()) {
        Some(job) => cluster
            .find::<Job>(Some(namespace), job)
            .await
            .map_err(|e| read_failed(e, &format!("Job {job}")))?,
        None => None,
    };
    let target = chart.spec.target_namespace.as_deref().unwrap_or(namespace);
    let records = cluster
        .list_labelled(&ResourceRef::of::<Secret>(), Some(target), "owner", "helm")
        .await
        .map_err(|e| read_failed(e, "Helm release records"))?;
    let workloads = cluster
        .namespace_workloads(target)
        .await
        .map_err(|e| read_failed(e, &format!("workloads of {target}")))?;
    Ok(Some(chart_state(
        name,
        target,
        job.as_ref(),
        &records,
        &workloads,
    )))
}

fn read_failed(error: ClusterError, what: &str) -> ApiError {
    ApiError::from(error.into_problem(what))
}

/// The [`ChartState`] of release `name` in `namespace`, from the chart's Job, the metadata of the
/// Helm release Secrets in `namespace` and its workloads.
fn chart_state(
    name: &str,
    namespace: &str,
    job: Option<&Job>,
    records: &[ObjectMeta],
    workloads: &NamespaceObjects,
) -> ChartState {
    let job = job.map(|job| ChartJob {
        name: job.metadata.name.clone().unwrap_or_default(),
        failed_at: job
            .status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .and_then(|c| c.iter().find(|c| c.type_ == "Failed" && c.status == "True"))
            .and_then(|c| c.last_transition_time.as_ref())
            .map(|t| t.0),
    });
    let release = records
        .iter()
        .filter_map(|m| m.labels.as_ref())
        .filter(|l| l.get("name").is_some_and(|n| n == name))
        .filter_map(|l| {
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
        .max_by_key(|r| r.revision);
    let ours = |m: &ObjectMeta| {
        let annotation = |key| m.annotations.as_ref().and_then(|a| a.get(key));
        annotation(HELM_RELEASE_NAME_ANNOTATION).is_some_and(|n| n == name)
            && annotation(HELM_RELEASE_NAMESPACE_ANNOTATION).is_some_and(|n| n == namespace)
    };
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
    let failed_at = job.as_ref().and_then(|j| j.failed_at);
    let deployed_outside = release.as_ref().is_some_and(|r| {
        r.status == "deployed" && failed_at.is_some_and(|f| r.changed_at.is_some_and(|c| c > f))
    });
    ChartState {
        job,
        release,
        workloads: ready.len(),
        ready_workloads: ready.iter().filter(|r| **r).count(),
        deployed_outside,
    }
}

/// A state as the plan shows it, with why it failed.
fn state_of(progress: &Progress) -> (StepState, Option<String>) {
    match progress {
        Progress::Ready => (StepState::Ready, None),
        Progress::Failed(why) => (StepState::Failed, Some(why.clone())),
        Progress::Waiting => (StepState::Waiting, None),
        Progress::Pending => (StepState::Pending, None),
    }
}

/// What a step writes, as the review shows it: a Secret without its values.
#[expect(
    clippy::disallowed_methods,
    reason = "a component object of any kind, as YAML"
)]
fn write_view(write: &Write) -> ObjectWrite {
    let object = &write.object;
    let deletes = matches!(write.op, Op::Delete(_));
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
        timeout_seconds: check.timeout_seconds,
    }
}

/// A chart release as the plan shows it.
fn release_view(r: &ReleaseSettings) -> ComponentRelease {
    ComponentRelease {
        component: r.component.clone(),
        release: r.release.clone(),
        schema: r.schema.clone(),
        inline: r.inline,
        catalog: r.catalog.clone(),
        layer: r.layer.clone(),
        generated: r.generated.clone(),
        problems: r.problems.iter().map(ToString::to_string).collect(),
        write: r.write,
    }
}

/// A Secret key as the plan shows it, without its value.
fn secret_view(s: &SecretValue) -> ComponentSecret {
    ComponentSecret {
        component: s.component.clone(),
        key: secret_key(&s.secret),
        description: s.secret.description.trim().to_owned(),
        required: s.secret.required,
        generated: matches!(s.secret.generate, Some(Generate::Random { .. })),
        state: s.state,
    }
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
        .map_err(|e| ApiError::from(e.into_problem(&format!("{} {}", target.kind, target.name))))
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

/// The problem of a write the engine sent.
fn write_problem(error: ApplyError) -> ApiError {
    match error {
        ApplyError::Missing(missing) => refusal(&missing),
        ApplyError::Write {
            place, op, error, ..
        } => {
            let verb = if matches!(op, Op::Delete(_)) {
                "delete"
            } else {
                "patch"
            };
            let refused = Denied::new(
                verb,
                &place.resource.group,
                &place.resource.plural,
                place.namespace.as_deref(),
                Some(&place.name),
            );
            let what = format!("{} {}", place.resource.kind, place.name);
            crate::error::read_problem(to_zeabur(error), &what, refused)
        }
    }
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
        Refusal::Invalid { release, .. } => (
            format!("Correct the values of {release}, then review the plan again."),
            Message::new("problem.invalid.fix.componentValue").with("input", release),
        ),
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
