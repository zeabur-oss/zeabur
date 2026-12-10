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
//! [`zeabur_catalog::engine`] describes. Zeabur never changes a `HelmChartConfig` it did not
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
//! Every route is refused unless the person may do everything everywhere: writing a `HelmChart`
//! makes helm-controller run Helm as a cluster administrator.
//!
//! [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
//! [helm-controller]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/apis/helm.cattle.io/v1/types.go
//! [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
//! [ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;
use zeabur_catalog::api::{ComponentFile, Snapshot};
use zeabur_catalog::format::common::Generate;
use zeabur_catalog::format::component::{Health, LabelSelector, Release, SelectorOperator};
use zeabur_catalog::{InstallSource, Installation, migrate};
use zeabur_catalog_engine::{
    self, CHART_NAMESPACE, COMPONENT, Desired, FIELD_MANAGER, InputState, Inputs, MANAGED_BY,
    MANAGED_BY_ZEABUR, Manifests, PackagedChart, Progress, Refusal, SETTINGS_FIELD_MANAGER,
    Settings, Target, Values,
};
use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfig;
use zeabur_kube::helm_controller::helmcharts::HelmChart;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Node, PersistentVolume, Secret};
use zeabur_kube::k8s_openapi::api::networking::v1::{IPAddress, ServiceCIDR};
use zeabur_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::k8s_openapi::{ByteString, Resource as _};
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt, ClusterFacts, DynamicObject, ObjectTarget, Preconditions,
    ResourceRef, ServedResource, WriteBody, WriteRequest, Written,
};
use zeabur_model::PodSecurityLevel;
use zeabur_modules::cloudnative_pg::crd::ClusterImageCatalog;
use zeabur_modules::cloudnative_pg::{CLUSTER_IMAGE_CATALOGS, CLUSTERS, Rollout, rollouts};
use zeabur_modules::try_parsed;

use super::catalog::Catalog;
use super::node_shells::require_admin;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

#[expect(
    clippy::disallowed_types,
    reason = "a chart value, whose schema the chart owns"
)]
type ChartValue = Value;

const WHAT: &str = "installing components";

async fn send(
    cluster: &dyn Cluster,
    target: ObjectTarget,
    body: WriteBody,
    dry_run: bool,
    refused: Denied,
) -> Result<Written, ApiError> {
    let what = format!("{} {}", target.kind, target.name);
    let write = WriteRequest {
        target,
        body,
        dry_run,
    };
    cluster
        .write(&write)
        .await
        .map_err(|error| crate::error::read_problem(error, &what, refused))
}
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
    #[schema(value_type = BTreeMap<String, Settings>)]
    pub values: Values,
    /// The fields Zeabur takes over from other field managers, by object: a write whose
    /// `conflicts` are all listed is forced. Send the same to `plan` and to every `apply`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub take_over: Vec<TakeOver>,
}

/// The fields of one object that Zeabur takes over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TakeOver {
    /// The object's kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its namespace, for a namespaced object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// The fields, as a conflict names them.
    pub fields: Vec<String>,
}

/// A field of an object that another field manager owns with another value than Zeabur writes.
///
/// Zeabur's apply is not forced, so kube-apiserver refuses it with a conflict that names the
/// field and its manager [ssa-conflicts]. A forced apply takes the field over.
///
/// [ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FieldConflict {
    /// The field, as kube-apiserver names it, such as `.spec.version`.
    pub field: String,
    /// The field manager that owns it, such as `kubectl`.
    pub manager: String,
    /// The value now, YAML; absent when Zeabur cannot find the field in the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    /// The value Zeabur writes, YAML; absent when Zeabur cannot find the field in the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zeabur: Option<String>,
    /// The manager is a controller that writes the field again from its own source, such as
    /// Flux or Argo CD, so a value Zeabur writes does not stay.
    pub controller: bool,
}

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

impl From<engine::install::Warning> for ComponentWarning {
    fn from(warning: engine::install::Warning) -> Self {
        match warning {
            engine::install::Warning::Untested { component } => Self::Untested { component },
            engine::install::Warning::Privileged { component, level } => {
                Self::Privileged { component, level }
            }
            engine::install::Warning::Unchanged { component, values } => {
                Self::Unchanged { component, values }
            }
            engine::install::Warning::SomeNodes {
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
    #[schema(value_type = Object)]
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
}

/// A plan, the objects of each of its steps, and whether something Zeabur installed for the
/// component is on the cluster.
struct Planned {
    plan: ComponentPlan,
    objects: Vec<Vec<Placed>>,
    zeaburs: bool,
    /// The first required Secret key without a value, or release whose values fail its schema.
    missing: Option<Refusal>,
    /// The next step waits for the health checks of a component before it, so apply writes
    /// nothing yet.
    held: bool,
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
    let Planned { plan, zeaburs, .. } = world.plan(cluster.as_ref(), &id, &request).await?;
    if request.action == ComponentAction::Remove && !zeaburs {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!("Zeabur did not install {id}, so it does not remove it."),
        )));
    }
    Ok(Json(plan))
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
    let Planned {
        plan,
        objects,
        missing,
        held,
        ..
    } = world.plan(cluster.as_ref(), &id, &request).await?;
    if let Some(missing) = missing {
        return Err(refusal(&missing));
    }
    let next = plan
        .steps
        .iter()
        .zip(&objects)
        .find(|(s, _)| s.state != StepState::Ready);
    let unwritten = |plan| {
        Json(ComponentApplied {
            plan,
            written: Vec::new(),
        })
    };
    let Some((first, step)) = next else {
        return Ok(unwritten(plan));
    };
    if first.state == StepState::Failed || held {
        return Ok(unwritten(plan));
    }
    let installs = completes_install(&request, &plan, first);
    // A dry run of an object in a namespace that does not exist yet fails, so namespaces go
    // first.
    let (namespaces, rest): (Vec<&Placed>, Vec<&Placed>) =
        step.iter().partition(|o| o.target.kind == Namespace::KIND);
    let mut written = Vec::new();
    for (dry_run, group) in [
        (true, &namespaces),
        (false, &namespaces),
        (true, &rest),
        (false, &rest),
    ] {
        for object in group {
            let (body, verb) = match (&object.body, &object.uid) {
                (Some(body), _) => {
                    let body = serde_json::to_value(body)
                        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
                    (
                        apply_body(object.field_manager, body, object.force),
                        "patch",
                    )
                }
                (None, Some(uid)) => {
                    let preconditions = Preconditions {
                        uid: Some(uid.clone()),
                        ..Preconditions::default()
                    };
                    (WriteBody::Delete(preconditions), "delete")
                }
                (None, None) => continue,
            };
            let target = object.target.clone();
            let refused = Denied::new(
                verb,
                &target.resource().group,
                &target.plural,
                target.namespace(),
                Some(&target.name),
            );
            let deleting = matches!(body, WriteBody::Delete(_));
            let result = match send(cluster.as_ref(), target, body, dry_run, refused).await {
                Ok(result) => result,
                // The object went away after the plan read it, which is what the delete wants.
                Err(e) if deleting && e.0.kind == Kind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if !dry_run {
                written.push(ObjectWritten {
                    kind: object.target.kind.clone(),
                    name: object.target.name.clone(),
                    namespace: object.target.namespace().map(str::to_owned),
                    uid: result.uid,
                    resource_version: result.resource_version,
                    generation: result.generation,
                });
            }
        }
    }
    if installs && let Some((listed, _)) = world.snapshot.components.get_key_value(&id) {
        let installed = zeabur_telemetry::Feature::ComponentInstalled(listed.clone());
        crate::used::tell(&state, installed);
    }
    let plan = world.plan(cluster.as_ref(), &id, &request).await?.plan;
    Ok(Json(ComponentApplied { plan, written }))
}

/// The namespace Zeabur runs in.
pub(crate) fn zeabur_namespace(state: &AppState) -> String {
    state
        .settings
        .namespace
        .clone()
        .unwrap_or_else(|| "zeabur".to_owned())
}

/// Whether Zeabur plans a component installed as `source`: one it installed, or one that no tool
/// it knows manages. It refuses the others.
pub(crate) const fn plans(source: InstallSource) -> bool {
    matches!(source, InstallSource::Zeabur | InstallSource::Other)
}

/// The inline releases of a component Zeabur installed that it has not started: none of their
/// objects exist. A component installed before the catalog added such a release lacks it until
/// its plan is applied again.
pub(crate) async fn inline_unstarted(
    cluster: &dyn Cluster,
    file: &ComponentFile,
    facts: &ClusterFacts,
) -> Result<Vec<String>, ApiError> {
    let releases = engine::inline_releases(file, facts)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
    if releases.is_empty() {
        return Ok(Vec::new());
    }
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's resources")))?;
    let mut unstarted = Vec::new();
    for (release, objects) in releases {
        let mut started = false;
        for object in &objects {
            let (Some(types), Some(name)) = (&object.types, object.metadata.name.as_deref()) else {
                continue;
            };
            let group = types.api_version.rsplit_once('/').map_or("", |(g, _)| g);
            let Some(resource) = served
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
                .find_object(&resource.as_ref(), namespace, name)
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
/// writes ([`engine::holds::holds`]). None found means Zeabur did not install the component, so
/// nothing is out of date.
pub(crate) async fn zeaburs_outdated(
    cluster: &dyn Cluster,
    installation: &Installation,
    zeabur_namespace: &str,
) -> Result<bool, ApiError> {
    if !plans(installation.source) {
        return Ok(false);
    }
    let component = installation.component.as_str();
    let objects = zeabur_catalog::zeabur::objects(component, zeabur_namespace)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
    let mut written = false;
    let mut stale = false;
    for desired in &objects {
        let (Some(resource), Some(name)) = (
            zeabur_catalog::zeabur::resource(desired),
            desired.metadata.name.as_deref(),
        ) else {
            continue;
        };
        let what = format!("{} {name}", resource.kind);
        let found = cluster
            .find_object(&resource, desired.metadata.namespace.as_deref(), name)
            .await
            .map_err(|e| ApiError::from(e.into_problem(&what)))?;
        written |= found.is_some();
        stale |= !found.is_some_and(|f| engine::holds::holds(desired, &f));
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

/// One object of a step, to apply or to delete.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
struct Placed {
    target: ObjectTarget,
    /// The object to apply.
    body: Option<DynamicObject>,
    /// Without `body`: the uid of the object to delete, `None` when it is gone or already being
    /// deleted. The delete pins only the uid: a controller may write the object's status after
    /// the plan read it, and the removal deletes the object whatever its status is.
    uid: Option<String>,
    /// The field manager of the apply.
    field_manager: &'static str,
    /// The apply is forced: the request takes over every field it conflicts on.
    force: bool,
}

impl Placed {
    /// The deletion of `found`; an object already being deleted needs no second delete.
    #[expect(clippy::disallowed_types, reason = "component objects of any kind")]
    fn deletion(target: ObjectTarget, found: Option<DynamicObject>) -> Self {
        let uid = found
            .filter(|o| o.metadata.deletion_timestamp.is_none())
            .and_then(|o| o.metadata.uid);
        Self {
            target,
            body: None,
            uid,
            field_manager: FIELD_MANAGER,
            force: false,
        }
    }
}

/// One install step against the cluster.
struct PlannedStep {
    view: ComponentStep,
    placed: Vec<Placed>,
    /// Zeabur wrote an object of the step.
    ours: bool,
    /// An object of the step that exists and that Zeabur did not write.
    foreign: Option<String>,
}

/// What a plan is made against.
struct World {
    snapshot: Arc<Snapshot>,
    catalog: Arc<Catalog>,
    served: Vec<ServedResource>,
    /// The `kubernetes.io/arch` of every node.
    architectures: BTreeSet<String>,
    /// The cluster's `HelmChartConfig` has `spec.values`.
    config_values: bool,
    distribution: Option<&'static str>,
    platform: String,
    /// kube-apiserver's `gitVersion`.
    kube_version: String,
    /// The capabilities a running component gives.
    capabilities: BTreeSet<String>,
    /// The components found by more than CRDs a removal left.
    running: BTreeSet<String>,
    /// How each installed component was installed.
    sources: BTreeMap<String, InstallSource>,
    /// The components Zeabur wrote.
    written: BTreeSet<String>,
    /// The components the distribution packages, with their `HelmChart` in `kube-system`.
    packaged: BTreeMap<String, PackagedChart>,
    helm_releases: BTreeSet<String>,
    /// The namespace Zeabur runs in.
    zeabur_namespace: String,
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
        let facts = cluster
            .cluster_facts()
            .await
            .map_err(|e| ApiError::from(e.into_problem("the cluster's installed components")))?;
        let detected = zeabur_catalog::detect(&current.components, &facts);
        let running: BTreeSet<String> = detected
            .iter()
            .flat_map(|c| &c.installations)
            .filter(|i| i.running)
            .map(|i| i.component.clone())
            .collect();
        let capabilities = detected
            .iter()
            .filter(|c| c.installations.iter().any(|i| i.running))
            .map(|c| c.name.clone())
            .collect();
        let sources: BTreeMap<String, InstallSource> = detected
            .iter()
            .flat_map(|c| {
                c.installations
                    .iter()
                    .map(|i| (i.component.clone(), i.source))
            })
            .collect();
        let packaged = detected
            .iter()
            .flat_map(|c| &c.installations)
            .filter_map(|i| {
                Some((
                    i.component.clone(),
                    PackagedChart::new(i.packaged_chart.clone()?, i.version.as_deref()),
                ))
            })
            .collect();
        let written = engine::installed::written(&facts).into_values().collect();
        let served = cluster
            .served_resources()
            .await
            .map_err(|e| ApiError::from(e.into_problem("the cluster's resources")))?;
        if !served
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
        let nodes: Vec<Node> = cluster
            .list(None)
            .await
            .map_err(|e| ApiError::from(e.into_problem("the cluster's nodes")))?;
        let arch = |n: &Node| {
            n.metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("kubernetes.io/arch"))
                .cloned()
        };
        let platform = nodes
            .first()
            .and_then(arch)
            .map_or_else(|| "linux/amd64".to_owned(), |arch| format!("linux/{arch}"));
        let architectures = nodes.iter().filter_map(arch).collect();
        let config_values = config_has_values(cluster).await?;
        Ok(Self {
            snapshot,
            catalog: Arc::clone(&state.catalog),
            served,
            architectures,
            config_values,
            distribution: zeabur_catalog::distribution(&facts),
            platform,
            kube_version: facts.version.clone(),
            capabilities,
            running,
            sources,
            written,
            packaged,
            helm_releases: facts.helm_releases.clone(),
            zeabur_namespace: zeabur_namespace(state),
            now: (state.clock)(),
        })
    }

    async fn plan(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        request: &ComponentRequest,
    ) -> Result<Planned, ApiError> {
        match request.action {
            ComponentAction::Install => {
                self.install(cluster, id, &request.values, &request.take_over)
                    .await
            }
            ComponentAction::Remove => self.remove(cluster, id, &request.take_over).await,
        }
    }

    /// What earlier installs of `components` wrote: the `spec.values` of the `HelmChartConfig`
    /// of each chart release, the values of each inline release's inputs, and the keys of each
    /// Secret, where Zeabur wrote them for the component. The values of a `HelmChart` that still
    /// has the annotation of [`migrate::INPUTS`] go into the layer, and its release goes into the
    /// second set, as `component/release`.
    async fn kept(
        &self,
        cluster: &dyn Cluster,
        components: &[String],
    ) -> Result<(Values, BTreeSet<String>), ApiError> {
        let mut kept = Values::new();
        let mut unmigrated = BTreeSet::new();
        for id in components {
            let Some(file) = self.snapshot.components.get(id) else {
                continue;
            };
            let mut settings = Settings::default();
            for release in file.declaration.releases.iter().filter_map(Release::helm) {
                let name = release.helm_name();
                let layer = find::<HelmChartConfig>(cluster, Some(CHART_NAMESPACE), name, id)
                    .await?
                    .and_then(|c| match c.spec.values {
                        Some(Value::Object(layer)) => Some(layer),
                        _ => None,
                    })
                    .unwrap_or_default();
                let old = find::<HelmChart>(cluster, Some(CHART_NAMESPACE), name, id)
                    .await?
                    .and_then(|c| c.metadata.annotations?.remove(migrate::INPUTS));
                let layer = match old {
                    Some(annotation) => {
                        unmigrated.insert(format!("{id}/{}", release.name));
                        migrate::layer(file, &release.name, &annotation, layer)
                    }
                    None => layer,
                };
                if !layer.is_empty() {
                    settings.releases.insert(release.name.clone(), layer);
                }
            }
            for (release, holder) in engine::input_holders(file) {
                let Some(target) = self.place(&holder) else {
                    continue;
                };
                let layer = read(cluster, &target)
                    .await?
                    .filter(|o| ours(&o.metadata, id))
                    .and_then(|o| o.metadata.annotations?.remove(engine::objects::INPUTS))
                    .and_then(|a| serde_json::from_str::<Map<String, engine::ChartValue>>(&a).ok())
                    .unwrap_or_default();
                if !layer.is_empty() {
                    settings.releases.insert(release, layer);
                }
            }
            let mut secrets = BTreeMap::new();
            for secret in &file.declaration.secrets {
                let at = &secret.secret_ref;
                let namespace = at.namespace.clone().unwrap_or_default();
                let key = (namespace.clone(), at.name.clone());
                if !secrets.contains_key(&key) {
                    let found = our_secret(cluster, &namespace, &at.name, id).await?;
                    secrets.insert(key.clone(), found);
                }
                let value = secrets
                    .get(&key)
                    .and_then(Option::as_ref)
                    .and_then(|values| values.get(&at.key))
                    .and_then(|b| String::from_utf8(b.clone()).ok());
                if let Some(value) = value {
                    settings
                        .secrets
                        .insert(engine::inputs::secret_key(secret), value);
                }
            }
            if settings != Settings::default() {
                kept.insert(id.clone(), settings);
            }
        }
        Ok((kept, unmigrated))
    }

    fn target(&self) -> Target<'_> {
        Target {
            distribution: self.distribution,
            architectures: &self.architectures,
            platform: &self.platform,
            kube_version: &self.kube_version,
            capabilities: &self.capabilities,
            components: &self.running,
            written: &self.written,
            packaged: &self.packaged,
            zeabur_namespace: &self.zeabur_namespace,
        }
    }

    /// Refuses a component that is installed and that Zeabur did not install.
    /// Refuses an install that writes a person's layer when the cluster's `HelmChartConfig` has
    /// no `spec.values`.
    fn refuse_without_config_values(
        &self,
        install: &engine::install::Install,
    ) -> Result<(), ApiError> {
        if !self.config_values
            && install
                .steps
                .iter()
                .flat_map(|s| &s.objects)
                .any(|d| d.field_manager == SETTINGS_FIELD_MANAGER)
        {
            return Err(ApiError::from(Problem::new(
                Kind::Invalid,
                "This cluster's HelmChartConfig has no spec.values, which holds the values a \
                 person sets. Upgrade K3s or RKE2 to a release with helm-controller v0.16.27 or \
                 later (K3s or RKE2 1.33 or later), then review the plan again.",
            )));
        }
        Ok(())
    }

    fn refuse_installed_elsewhere(&self, id: &str) -> Result<(), ApiError> {
        if self.sources.get(id).is_some_and(|s| !plans(*s)) {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                format!(
                    "{id} is installed, and Zeabur did not install it. Zeabur does not change a \
                     component it did not install."
                ),
            )));
        }
        Ok(())
    }

    async fn install(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        given: &Values,
        taken: &[TakeOver],
    ) -> Result<Planned, ApiError> {
        self.refuse_installed_elsewhere(id)?;
        let install = self.engine_install(cluster, id, given).await?;
        self.refuse_without_config_values(&install)?;
        let missing = install.missing();
        let mut steps = Vec::new();
        let mut placed_steps = Vec::new();
        let mut managed = BTreeSet::new();
        let mut warnings: Vec<ComponentWarning> = install
            .warnings
            .into_iter()
            .map(ComponentWarning::from)
            .collect();
        let mut checks: Vec<ComponentCheck> = Vec::new();
        let mut checked = BTreeSet::new();
        let mut held = false;
        for (i, step) in install.steps.iter().enumerate() {
            let steps_ready = steps
                .iter()
                .all(|s: &ComponentStep| s.state == StepState::Ready);
            let checks_ready = checks.iter().all(|c| c.state == StepState::Ready);
            held |= steps_ready && !checks_ready;
            let later = install.steps.get(i + 1..).unwrap_or_default();
            let planned = self
                .install_step(cluster, step, later, steps_ready && checks_ready, taken)
                .await?;
            if planned.foreign.is_some()
                && let Some(values) = config_values(step)
            {
                warnings.push(ComponentWarning::Unchanged {
                    component: step.component.clone(),
                    values,
                });
                continue;
            }
            if let Some(object) = planned.foreign {
                return Err(ApiError::from(Problem::new(
                    Kind::Conflict,
                    format!(
                        "{object} of {} already exists, and Zeabur did not write it. Zeabur does \
                         not change a component it did not install.",
                        step.component
                    ),
                )));
            }
            if planned.ours {
                managed.insert(step.component.clone());
            }
            steps.push(planned.view);
            placed_steps.push(planned.placed);
            // A component's health checks run once its steps are ready, and the next component's
            // steps wait for them: a chart can need the webhook of an operator installed before
            // it. A target written again after its contributor is not waited for twice.
            let next_other = later.first().is_none_or(|s| s.component != step.component);
            if next_other
                && install.components.contains(&step.component)
                && let Some(file) = self.snapshot.components.get(&step.component)
                && checked.insert(step.component.clone())
            {
                let ready = steps.iter().all(|s| s.state == StepState::Ready);
                checks.extend(self.checks(cluster, file, ready).await?);
            }
        }
        self.refuse_releases_elsewhere(&install.steps, &managed)?;
        warnings.extend(self.restarts(cluster, &install.steps).await?);
        let ready = steps.iter().all(|s| s.state == StepState::Ready);
        for component in &install.components {
            let Some(file) = self.snapshot.components.get(component) else {
                continue;
            };
            if checked.insert(component.clone()) {
                checks.extend(self.checks(cluster, file, ready).await?);
            }
        }
        let done = ready && checks.iter().all(|c| c.state == StepState::Ready);
        let releases = install.settings.iter().map(release_view).collect();
        let secrets = install.secrets.iter().map(secret_view).collect();
        Ok(Planned {
            plan: ComponentPlan {
                action: ComponentAction::Install,
                catalog_version: self.snapshot.index.catalog.version.clone(),
                components: install.components,
                steps,
                checks,
                warnings,
                releases,
                secrets,
                leftovers: Vec::new(),
                done,
            },
            objects: placed_steps,
            zeaburs: !managed.is_empty(),
            missing,
            held,
        })
    }

    /// Refuses a Helm release of the same name that no `HelmChart` of Zeabur's made: removing the
    /// chart would uninstall someone else's release.
    fn refuse_releases_elsewhere(
        &self,
        steps: &[engine::steps::Step],
        managed: &BTreeSet<String>,
    ) -> Result<(), ApiError> {
        let elsewhere = steps.iter().find(|step| {
            let Some(file) = self.snapshot.components.get(&step.component) else {
                return false;
            };
            config_values(step).is_none()
                && !managed.contains(&step.component)
                && file
                    .declaration
                    .releases
                    .iter()
                    .filter_map(Release::helm)
                    .any(|r| {
                        r.name == step.release
                            && self.helm_releases.contains(&format!(
                                "{}/{}",
                                r.namespace,
                                r.helm_name()
                            ))
                    })
        });
        if let Some(step) = elsewhere {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                format!(
                    "{} is already installed, and not by Zeabur. Zeabur does not change a \
                     component it did not install.",
                    step.component
                ),
            )));
        }
        Ok(())
    }

    /// One step of an install: how far it has come, its objects, and whether Zeabur wrote one
    /// of them. An object whose kind the cluster does not serve waits for an earlier step, and
    /// fails once those are ready.
    ///
    /// An object a `later` step of the plan writes again is also current when it holds that
    /// write: a target written before its contributor and again after it is done once it has
    /// the contributor's values.
    ///
    /// The write of an object that exists and changes is dry-run first: a field another manager
    /// owns with another value fails the step, unless `taken` lists it for the object, which
    /// forces the write.
    /// The databases that restart because `steps` change an image they follow: each
    /// `ClusterImageCatalog` whose image of a major version changes restarts the PostgreSQL
    /// `Cluster`s that name it and that major.
    #[expect(clippy::disallowed_types, reason = "component objects of any kind")]
    async fn restarts(
        &self,
        cluster: &dyn Cluster,
        steps: &[engine::steps::Step],
    ) -> Result<Vec<ComponentWarning>, ApiError> {
        let mut warnings = Vec::new();
        let mut clusters: Option<Vec<DynamicObject>> = None;
        for step in steps {
            for desired in &step.objects {
                let Some(target) = self.place(desired) else {
                    continue;
                };
                if target.resource() != CLUSTER_IMAGE_CATALOGS.resource() {
                    continue;
                }
                let Ok(next) = try_parsed::<ClusterImageCatalog>(&desired.object) else {
                    continue;
                };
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
                let databases = rollouts(&target.name, &now.spec, &next.spec, &listed);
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

    async fn install_step(
        &self,
        cluster: &dyn Cluster,
        step: &engine::steps::Step,
        later: &[engine::steps::Step],
        earlier_ready: bool,
        taken: &[TakeOver],
    ) -> Result<PlannedStep, ApiError> {
        let mut progress = Vec::new();
        let mut refused = None;
        let mut writes = Vec::new();
        let mut placed = Vec::new();
        let mut zeaburs = false;
        let mut foreign = None;
        for desired in &step.objects {
            let Some(target) = self.place(desired) else {
                let kind = kind(&desired.object);
                progress.push(if earlier_ready {
                    Progress::Failed(format!("the cluster does not serve {kind}"))
                } else {
                    Progress::Pending
                });
                writes.push(view(&desired.object, None, Some(&desired.namespace)));
                continue;
            };
            let mut body = desired.object.clone();
            if let Some(namespace) = target.namespace() {
                body.metadata.namespace = Some(namespace.to_owned());
            }
            let mut found = read(cluster, &target).await?;
            if let Some(found) = found.as_mut() {
                with_secret_values(cluster, &target, &step.component, found).await?;
            }
            let mut admission = Vec::new();
            if let Some(found) = &found {
                if target.kind == Namespace::KIND {
                    if relabels(&body, found) {
                        admission = warnings(cluster, &target, &body).await?;
                        if admission.iter().any(|w| breaks_level(w)) {
                            keep_level(&mut body.metadata, &found.metadata);
                        }
                    }
                } else if ours(&found.metadata, &step.component) {
                    zeaburs = true;
                } else {
                    foreign.get_or_insert_with(|| format!("{} {}", target.kind, target.name));
                }
            }
            let again = later
                .iter()
                .flat_map(|s| &s.objects)
                .rev()
                .find(|d| self.place(d).as_ref() == Some(&target));
            let held = again
                .zip(found.as_ref())
                .is_some_and(|(d, found)| engine::holds::holds(&d.object, found));
            let changes = !held
                && found.as_ref().is_some_and(|found| {
                    !engine::holds::holds(&body, found)
                        || (target.kind == Namespace::KIND && relabels(&body, found))
                });
            let conflicts = if changes && desired.field_manager == FIELD_MANAGER {
                conflicts(cluster, &target, &body, found.as_ref()).await?
            } else {
                Vec::new()
            };
            let force = !conflicts.is_empty() && takes_over(taken, &target, &conflicts);
            if !conflicts.is_empty() && !force {
                refused.get_or_insert_with(|| conflict_message(&target, &conflicts));
            }
            progress.push(if changes {
                Progress::Pending
            } else {
                self.progress(cluster, &target, found.as_ref()).await?
            });
            let mut write = view(&body, Some(&target), None);
            write.warnings = admission;
            write.conflicts = conflicts;
            write.take_over = force;
            writes.push(write);
            placed.push(Placed {
                target,
                body: Some(body),
                uid: None,
                field_manager: desired.field_manager,
                force,
            });
        }
        let (state, message) = refused.map_or_else(
            || combine(&progress),
            |message| (StepState::Failed, Some(message)),
        );
        let view = ComponentStep {
            component: step.component.clone(),
            release: step.release.clone(),
            state,
            message,
            writes,
        };
        Ok(PlannedStep {
            view,
            placed,
            ours: zeaburs,
            foreign,
        })
    }

    /// The steps of `file` a removal deletes: its settings configs, and no values from other
    /// components.
    async fn removed_steps(
        &self,
        file: &ComponentFile,
    ) -> Result<Vec<engine::steps::Step>, ApiError> {
        let manifests = self.manifests([file]).await?;
        engine::steps::removal_steps_of(
            file,
            &self.snapshot.index.catalog.version,
            &manifests,
            &self.zeabur_namespace,
        )
        .map_err(|r| refusal(&r))
    }

    async fn remove(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        taken: &[TakeOver],
    ) -> Result<Planned, ApiError> {
        let file = self
            .snapshot
            .components
            .get(id)
            .ok_or_else(|| refusal(&Refusal::Unknown(id.to_owned())))?;
        let needing: BTreeSet<String> = self.running.union(&self.written).cloned().collect();
        let needing = engine::snapshot::needed_by(&self.snapshot, id, &needing);
        if !needing.is_empty() {
            return Err(needed(&needing.join(", "), id));
        }
        let version = &self.snapshot.index.catalog.version;
        let own = self.removed_steps(file).await?;
        let mut zeaburs = false;
        let mut leftovers = file.declaration.leftovers.clone();
        leftovers.extend(engine::inputs::input_secrets(file));
        let (rewrites, emptied) = self.rewrites_without(cluster, id, taken).await?;
        let (mut steps, mut placed_steps): (Vec<_>, Vec<_>) =
            rewrites.into_iter().map(|p| (p.view, p.placed)).unzip();
        for step in own.iter().rev().chain(&emptied) {
            let mut writes = Vec::new();
            let mut placed = Vec::new();
            let mut progress = Vec::new();
            for desired in step.objects.iter().rev() {
                if kind(&desired.object) == Namespace::KIND {
                    continue;
                }
                let Some(target) = self.place(desired) else {
                    continue;
                };
                let found = read(cluster, &target)
                    .await?
                    .filter(|o| ours(&o.metadata, &step.component));
                // A release whose layer was never written has no settings config to delete.
                if desired.field_manager == SETTINGS_FIELD_MANAGER && found.is_none() {
                    continue;
                }
                if target.kind == CustomResourceDefinition::KIND {
                    if found.is_some() {
                        leftovers.push(format!(
                            "{}/{}",
                            CustomResourceDefinition::URL_PATH_SEGMENT,
                            target.name
                        ));
                    }
                    continue;
                }
                zeaburs |= found.is_some();
                progress.push(gone(found.as_ref()));
                let mut write = view(&desired.object, Some(&target), None);
                write.op = WriteOp::Delete;
                write.yaml = None;
                writes.push(write);
                placed.push(Placed::deletion(target, found));
            }
            if writes.is_empty() {
                continue;
            }
            let (state, message) = combine(&progress);
            steps.push(ComponentStep {
                component: step.component.clone(),
                release: step.release.clone(),
                state,
                message,
                writes,
            });
            placed_steps.push(placed);
        }
        if zeaburs {
            self.still_used(cluster, file).await?;
        }
        Ok(Planned {
            plan: ComponentPlan {
                action: ComponentAction::Remove,
                catalog_version: version.clone(),
                components: vec![id.to_owned()],
                done: steps.iter().all(|s| s.state == StepState::Ready),
                steps,
                checks: Vec::new(),
                warnings: Vec::new(),
                releases: Vec::new(),
                secrets: Vec::new(),
                leftovers,
            },
            objects: placed_steps,
            zeaburs,
            missing: None,
            held: false,
        })
    }

    /// The engine's install of `id` with `given` values over the kept ones, and the files of its
    /// manifest releases. A step whose `skipIfPresent` CRDs the cluster has keeps only its
    /// namespaces: the engine writes each namespace in the first release that uses it, and later
    /// releases need it.
    async fn engine_install(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        given: &Values,
    ) -> Result<engine::install::Install, ApiError> {
        let target = self.target();
        let order =
            engine::install::components(&self.snapshot, id, &target).map_err(|r| refusal(&r))?;
        // A contribution writes its target's chart again, with the target's kept values.
        let targets = self.targets(&order);
        let written: Vec<String> = order
            .iter()
            .chain(&targets)
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (kept, unmigrated) = self.kept(cluster, &written).await?;
        let packaged = self.packaged_targets(cluster, &targets).await?;
        let manifests = self
            .manifests(
                order
                    .iter()
                    .chain(targets.iter().filter(|c| packaged.contains_key(*c)))
                    .filter_map(|c| self.snapshot.components.get(c)),
            )
            .await?;
        let addresses = self.addresses(cluster, &order, given, &kept).await?;
        let inputs = Inputs {
            given,
            kept: &kept,
            addresses: addresses.as_ref(),
            unmigrated: &unmigrated,
        };
        let target = Target {
            packaged: &packaged,
            ..target
        };
        let mut install = engine::install::install(&self.snapshot, id, &target, &manifests, inputs)
            .map_err(|r| refusal(&r))?;
        for step in &mut install.steps {
            if skipped(cluster, step).await? {
                step.objects.retain(|d| kind(&d.object) == Namespace::KIND);
            }
        }
        install.steps.retain(|s| !s.objects.is_empty());
        Ok(install)
    }

    /// The cluster's Service addresses, read only when a component of `order` needs Zeabur to
    /// pick a `ClusterIP` that is neither given nor kept.
    async fn addresses(
        &self,
        cluster: &dyn Cluster,
        order: &[String],
        given: &Values,
        kept: &Values,
    ) -> Result<Option<engine::inputs::ServiceAddresses>, ApiError> {
        let has = |values: &Values, id: &str, release: &str, path: &str| {
            values
                .get(id)
                .and_then(|s| s.releases.get(release))
                .and_then(|layer| engine::inputs::lookup(layer, path))
                .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
        };
        let needed = order.iter().any(|id| {
            self.snapshot.components.get(id).is_some_and(|file| {
                let releases = file.declaration.releases.iter().filter_map(Release::helm);
                releases.into_iter().any(|r| {
                    r.generated.iter().any(|g| {
                        g.generate == Generate::ClusterIp
                            && !has(given, id, &r.name, &g.path)
                            && !has(kept, id, &r.name, &g.path)
                    })
                })
            })
        });
        if !needed {
            return Ok(None);
        }
        let problem =
            |e: ClusterError| ApiError::from(e.into_problem("the cluster's Service addresses"));
        let cidrs = cluster
            .list::<ServiceCIDR>(None)
            .await
            .map_err(problem)?
            .into_iter()
            .flat_map(|c| c.spec.and_then(|s| s.cidrs).unwrap_or_default())
            .collect();
        let taken = cluster
            .list::<IPAddress>(None)
            .await
            .map_err(problem)?
            .into_iter()
            .filter_map(|a| a.metadata.name?.parse().ok())
            .collect();
        Ok(Some(engine::inputs::ServiceAddresses { cidrs, taken }))
    }

    /// The files of the manifest releases of `files`.
    async fn manifests(
        &self,
        files: impl IntoIterator<Item = &ComponentFile>,
    ) -> Result<Manifests, ApiError> {
        let mut downloads = Vec::new();
        for file in files {
            downloads.extend(engine::steps::downloads(file).map_err(|r| refusal(&r))?);
        }
        self.catalog.manifests(downloads).await
    }

    /// The components that `ids` add values to.
    fn targets(&self, ids: &[String]) -> Vec<String> {
        let mut targets: Vec<_> = ids
            .iter()
            .filter_map(|id| self.snapshot.components.get(id))
            .flat_map(|f| &f.declaration.contributes)
            .map(|c| c.target.component.clone())
            .collect();
        targets.sort_unstable();
        targets.dedup();
        targets
    }

    /// Check ownership before the engine validates the version of a config it would write.
    async fn packaged_targets(
        &self,
        cluster: &dyn Cluster,
        targets: &[String],
    ) -> Result<BTreeMap<String, PackagedChart>, ApiError> {
        let mut packaged = self.packaged.clone();
        if self
            .served
            .iter()
            .any(|r| r.group == HelmChartConfig::GROUP && r.kind == HelmChartConfig::KIND)
        {
            for component in targets {
                let Some(chart) = packaged.get_mut(component) else {
                    continue;
                };
                let name = chart.name();
                let config = cluster
                    .find_object(
                        &ResourceRef::of::<HelmChartConfig>(),
                        Some(CHART_NAMESPACE),
                        name,
                    )
                    .await
                    .map_err(|e| {
                        ApiError::from(e.into_problem(&format!("HelmChartConfig {name}")))
                    })?;
                if config.is_some_and(|o| !ours(&o.metadata, component)) {
                    chart.keep_config();
                }
            }
        }
        Ok(packaged)
    }

    /// The steps that write the targets of `id`'s contributions again without them, and the ones
    /// of those that leave a config empty. Zeabur leaves a config it did not write as it is, and
    /// keeps a config that has values in `spec.values`, the person's layer.
    ///
    /// A removal runs them first, so helm-controller installs each target without the values
    /// before the objects it used go, and deletes an empty config last.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    async fn rewrites_without(
        &self,
        cluster: &dyn Cluster,
        id: &str,
        taken: &[TakeOver],
    ) -> Result<(Vec<PlannedStep>, Vec<engine::steps::Step>), ApiError> {
        let targets = self.targets(&[id.to_owned()]);
        let (kept, unmigrated) = self.kept(cluster, &targets).await?;
        let packaged = self.packaged_targets(cluster, &targets).await?;
        let remaining: Vec<_> = self.written.iter().filter(|c| *c != id).cloned().collect();
        let remaining_targets = self.targets(&remaining);
        let manifests = self
            .manifests(
                targets
                    .iter()
                    .filter(|c| packaged.contains_key(*c) && remaining_targets.contains(c))
                    .filter_map(|c| self.snapshot.components.get(c)),
            )
            .await?;
        let inputs = Inputs {
            given: &Values::new(),
            kept: &kept,
            addresses: None,
            unmigrated: &unmigrated,
        };
        let target = Target {
            packaged: &packaged,
            ..self.target()
        };
        let rewrites = engine::install::without(&self.snapshot, id, &target, &manifests, inputs)
            .map_err(|r| refusal(&r))?;
        let mut planned_steps: Vec<PlannedStep> = Vec::new();
        let mut emptied = Vec::new();
        for mut step in rewrites {
            if skipped(cluster, &step).await? {
                step.objects.retain(|d| kind(&d.object) == Namespace::KIND);
                if step.objects.is_empty() {
                    continue;
                }
            }
            let mut empty = config_values(&step).is_some_and(|v| v.is_empty());
            if empty {
                let found = match step.objects.first().and_then(|d| self.place(d)) {
                    Some(target) => read(cluster, &target).await?,
                    None => None,
                };
                // A config already deleted has no values to clear.
                let Some(found) = found else {
                    continue;
                };
                empty = found
                    .data
                    .get("spec")
                    .and_then(|s| s.get("values"))
                    .and_then(Value::as_object)
                    .is_none_or(Map::is_empty);
            }
            let earlier_ready = planned_steps
                .iter()
                .all(|s| s.view.state == StepState::Ready);
            let planned = self
                .install_step(cluster, &step, &[], earlier_ready, taken)
                .await?;
            if planned.foreign.is_some() {
                continue;
            }
            if empty {
                emptied.push(step);
            }
            planned_steps.push(planned);
        }
        Ok((planned_steps, emptied))
    }

    /// Refuses a removal while objects of the component's custom resources are in use, or volumes
    /// use its CSI drivers [installers]. An object is in use when Zeabur wrote it for another
    /// component, or when nobody labelled it and it is outside the component's namespaces.
    ///
    /// [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
    async fn still_used(
        &self,
        cluster: &dyn Cluster,
        file: &ComponentFile,
    ) -> Result<(), ApiError> {
        let d = &file.declaration;
        let own: BTreeSet<&str> = d.releases.iter().filter_map(Release::namespace).collect();
        let mut users = Vec::new();
        for crd in &d.detection.crds {
            if d.internal_crds.contains(crd) {
                continue;
            }
            let Some((plural, group)) = crd.split_once('.') else {
                continue;
            };
            let Some(served) = self
                .served
                .iter()
                .find(|r| r.group == group && r.resource == plural)
            else {
                continue;
            };
            let resource = ResourceRef::new(
                &served.group,
                &served.version,
                &served.resource,
                &served.kind,
            );
            let objects = cluster
                .list_kind(&resource, None)
                .await
                .map_err(|e| ApiError::from(e.into_problem(&format!("{crd} objects"))))?;
            for object in objects {
                let namespace = object.metadata.namespace.clone().unwrap_or_default();
                let written_for = object
                    .metadata
                    .labels
                    .as_ref()
                    .and_then(|l| l.get(COMPONENT));
                let user = written_for.map_or_else(
                    || !own.contains(namespace.as_str()),
                    |component| *component != file.id,
                );
                if user {
                    let name = object.metadata.name.unwrap_or_default();
                    users.push(if namespace.is_empty() {
                        format!("{} {name}", served.kind)
                    } else {
                        format!("{} {namespace}/{name}", served.kind)
                    });
                }
            }
        }
        if !d.detection.csi_drivers.is_empty() {
            let volumes: Vec<PersistentVolume> = cluster
                .list(None)
                .await
                .map_err(|e| ApiError::from(e.into_problem("the cluster's volumes")))?;
            for volume in volumes {
                let driver = volume
                    .spec
                    .as_ref()
                    .and_then(|s| s.csi.as_ref())
                    .map(|c| c.driver.clone());
                if driver.is_some_and(|d| file.declaration.detection.csi_drivers.contains(&d)) {
                    users.push(format!(
                        "PersistentVolume {}",
                        volume.metadata.name.unwrap_or_default()
                    ));
                }
            }
        }
        if users.is_empty() {
            return Ok(());
        }
        let more = users.len().saturating_sub(5);
        users.truncate(5);
        let list = if more > 0 {
            format!("{} and {more} more", users.join(", "))
        } else {
            users.join(", ")
        };
        let mut problem = Problem::new(
            Kind::Conflict,
            format!("{list} still use {}. Delete them first.", file.id),
        );
        problem.summary = Message::new("problem.summary.inUse")
            .with("users", users.join(", "))
            .with("more", more.to_string());
        problem.fix_for_occasion(
            "Delete them first, then remove it again.",
            Message::new("problem.conflict.fix.inUse"),
        );
        Err(ApiError::from(problem))
    }

    /// Where an object goes: its resource from discovery and its namespace; `None` while the
    /// cluster does not serve its kind.
    fn place(&self, desired: &Desired) -> Option<ObjectTarget> {
        let types = desired.object.types.as_ref()?;
        let metadata = &desired.object.metadata;
        let name = metadata.name.clone()?;
        let (group, _) = types
            .api_version
            .split_once('/')
            .unwrap_or(("", &types.api_version));
        let served = self
            .served
            .iter()
            .find(|r| r.group == group && r.kind == types.kind)?;
        let namespace = if served.namespaced {
            metadata
                .namespace
                .clone()
                .unwrap_or_else(|| desired.namespace.clone())
        } else {
            String::new()
        };
        Some(ObjectTarget {
            api_version: types.api_version.clone(),
            kind: types.kind.clone(),
            plural: served.resource.clone(),
            namespace,
            name,
        })
    }

    #[expect(
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    async fn progress(
        &self,
        cluster: &dyn Cluster,
        target: &ObjectTarget,
        found: Option<&DynamicObject>,
    ) -> Result<Progress, ApiError> {
        let Some(found) = found else {
            return Ok(Progress::Pending);
        };
        if target.kind == HelmChartConfig::KIND {
            let resource = ResourceRef::of::<HelmChart>();
            let what = format!("HelmChart {}", target.name);
            let chart = cluster
                .find_object(&resource, Some(CHART_NAMESPACE), &target.name)
                .await
                .map_err(|e| ApiError::from(e.into_problem(&what)))?
                .map(DynamicObject::try_parse::<HelmChart>)
                .transpose()
                .map_err(|e| {
                    ApiError::from(ClusterError::Decode(e.to_string()).into_problem(&what))
                })?
                .unwrap_or_default();
            let job = self.job(cluster, &chart).await?;
            return Ok(engine::progress::config_progress(
                &found.metadata,
                &chart,
                job.as_ref(),
            ));
        }
        if target.kind != HelmChart::KIND {
            let (group, _) = target
                .api_version
                .split_once('/')
                .unwrap_or(("", &target.api_version));
            return Ok(engine::progress::object_progress(
                group,
                &target.kind,
                Some(found),
                self.now,
            ));
        }
        let chart: HelmChart = found.clone().try_parse().unwrap_or_default();
        let job = self.job(cluster, &chart).await?;
        Ok(engine::progress::chart_progress(&chart, job.as_ref()))
    }

    /// The Job a `HelmChart`'s status names.
    async fn job(&self, cluster: &dyn Cluster, chart: &HelmChart) -> Result<Option<Job>, ApiError> {
        let job_name = chart.status.as_ref().and_then(|s| s.job_name.clone());
        let job = match job_name {
            Some(name) => {
                let resource = ResourceRef::of::<Job>();
                cluster
                    .find_object(&resource, Some(CHART_NAMESPACE), &name)
                    .await
                    .map_err(|e| ApiError::from(e.into_problem(&format!("Job {name}"))))?
                    .and_then(|o| o.try_parse::<Job>().ok())
            }
            None => None,
        };
        Ok(job)
    }

    async fn checks(
        &self,
        cluster: &dyn Cluster,
        file: &ComponentFile,
        ready: bool,
    ) -> Result<Vec<ComponentCheck>, ApiError> {
        let now = self.now;
        let mut checks = Vec::new();
        for check in &file.declaration.health {
            let resource = engine::progress::health_resource(&check.resource, &self.served);
            let progress = match resource {
                Some(resource) if ready => {
                    let objects = self.check_objects(cluster, file, check, resource).await?;
                    engine::progress::check_progress(check, resource, &objects, now)
                }
                None if ready => Progress::Waiting,
                Some(_) | None => Progress::Pending,
            };
            let (state, message) = match progress {
                Progress::Ready => (StepState::Ready, None),
                Progress::Failed(why) => (StepState::Failed, Some(why)),
                Progress::Waiting => (StepState::Waiting, None),
                Progress::Pending => (StepState::Pending, None),
            };
            checks.push(ComponentCheck {
                component: file.id.clone(),
                name: check.name.clone(),
                state,
                advice: check.advice.clone(),
                message,
                timeout_seconds: engine::progress::timeout_seconds(&check.timeout),
            });
        }
        Ok(checks)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    async fn check_objects(
        &self,
        cluster: &dyn Cluster,
        file: &ComponentFile,
        check: &Health,
        served: &ServedResource,
    ) -> Result<Vec<DynamicObject>, ApiError> {
        let r = &check.resource;
        let resource = ResourceRef::new(
            &served.group,
            &served.version,
            &served.resource,
            &served.kind,
        );
        let namespace = r.namespace.clone().or_else(|| {
            file.declaration
                .releases
                .first()
                .and_then(|x| x.namespace().map(str::to_owned))
        });
        let namespace = served.namespaced.then_some(namespace).flatten();
        let what = format!("{} objects of {}", served.kind, file.id);
        if let Some(name) = &r.name {
            let found = cluster
                .find_object(&resource, namespace.as_deref(), name)
                .await
                .map_err(|e| ApiError::from(e.into_problem(&what)))?;
            return Ok(found.into_iter().collect());
        }
        let objects = cluster
            .list_objects(&resource, namespace.as_deref())
            .await
            .map_err(|e| ApiError::from(e.into_problem(&what)))?
            .unwrap_or_default();
        let selector = r.selector.clone().unwrap_or_default();
        Ok(objects
            .into_iter()
            .filter(|o| selects(&selector, o.metadata.labels.as_ref()))
            .collect())
    }
}

/// How far deleting `found` has come.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
const fn gone(found: Option<&DynamicObject>) -> Progress {
    match found {
        None => Progress::Ready,
        Some(o) if o.metadata.deletion_timestamp.is_some() => Progress::Waiting,
        Some(_) => Progress::Pending,
    }
}

/// The values of a step's `HelmChartConfig`; `None` when it has none or the step writes
/// something else.
fn config_values(step: &engine::steps::Step) -> Option<String> {
    step.objects.iter().find_map(|d| {
        let config: HelmChartConfig = d
            .object
            .clone()
            .try_parse()
            .ok()
            .filter(|_| kind(&d.object) == HelmChartConfig::KIND)?;
        config.spec.values_content
    })
}

/// A step's state from its objects': pending while one still needs a write, so changed values
/// replace a failed release; else failed, else waiting, else ready.
fn combine(progress: &[Progress]) -> (StepState, Option<String>) {
    if progress.contains(&Progress::Pending) {
        return (StepState::Pending, None);
    }
    if let Some(message) = progress.iter().find_map(|p| match p {
        Progress::Failed(m) => Some(m.clone()),
        Progress::Pending | Progress::Waiting | Progress::Ready => None,
    }) {
        return (StepState::Failed, Some(message));
    }
    let state = if progress.contains(&Progress::Waiting) {
        StepState::Waiting
    } else {
        StepState::Ready
    };
    (state, None)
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

/// Whether a warning of a namespace's dry run says that Pods in it break the new `enforce` level.
/// kube-apiserver checks the Pods that exist against a new level and warns; it does not refuse
/// [k8s-psa-namespace].
///
/// [k8s-psa-namespace]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
fn breaks_level(warning: &str) -> bool {
    warning.contains("violate the new PodSecurity enforce level")
}

/// Keeps the namespace's `enforce` label as it is found, or leaves it out when there is none:
/// Pods in the namespace break the level the component declares, and Pod Security admission would
/// refuse them once they are made again.
fn keep_level(desired: &mut ObjectMeta, found: &ObjectMeta) {
    let current = found
        .labels
        .as_ref()
        .and_then(|l| l.get(PodSecurityLevel::ENFORCE));
    let labels = desired.labels.get_or_insert_default();
    match current {
        Some(level) => {
            labels.insert(PodSecurityLevel::ENFORCE.to_owned(), level.clone());
        }
        None => {
            labels.remove(PodSecurityLevel::ENFORCE);
        }
    }
}

/// Whether every CRD of the step's `skipIfPresent` exists and Zeabur did not write it for the
/// component: the cluster already has what the release installs.
async fn skipped(cluster: &dyn Cluster, step: &engine::steps::Step) -> Result<bool, ApiError> {
    if step.skip_if_present.is_empty() {
        return Ok(false);
    }
    let resource = ResourceRef::of::<CustomResourceDefinition>();
    for name in &step.skip_if_present {
        let found = cluster
            .find_object(&resource, None, name)
            .await
            .map_err(|e| {
                ApiError::from(e.into_problem(&format!("CustomResourceDefinition {name}")))
            })?;
        if found.is_none_or(|o| ours(&o.metadata, &step.component)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether Zeabur wrote the object for `component`: its labels say so, or it has no component
/// label and Zeabur applied it. A controller can replace the labels of what it manages, as the
/// System Upgrade Controller does with its CRD when it starts.
fn ours(metadata: &ObjectMeta, component: &str) -> bool {
    let labels = metadata.labels.as_ref();
    let applied = || {
        metadata.managed_fields.iter().flatten().any(|m| {
            m.manager.as_deref() == Some(FIELD_MANAGER) && m.operation.as_deref() == Some("Apply")
        })
    };
    labels
        .and_then(|l| l.get(COMPONENT))
        .map_or_else(applied, |c| {
            c == component
                && labels
                    .and_then(|l| l.get(MANAGED_BY))
                    .is_some_and(|m| m == MANAGED_BY_ZEABUR)
        })
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn kind(object: &DynamicObject) -> &str {
    object.types.as_ref().map_or("", |t| t.kind.as_str())
}

/// A chart release as the plan shows it.
fn release_view(r: &engine::inputs::ReleaseSettings) -> ComponentRelease {
    ComponentRelease {
        component: r.component.clone(),
        release: r.release.clone(),
        schema: r.schema.clone(),
        inline: r.inline,
        catalog: r.catalog.clone(),
        layer: r.layer.clone(),
        generated: r.generated.clone(),
        problems: r.problems.clone(),
        write: r.write,
    }
}

/// A Secret key as the plan shows it, without its value.
fn secret_view(s: &engine::inputs::SecretValue) -> ComponentSecret {
    ComponentSecret {
        component: s.component.clone(),
        key: engine::inputs::secret_key(&s.secret),
        description: s.secret.description.trim().to_owned(),
        required: s.secret.required,
        generated: matches!(s.secret.generate, Some(Generate::Random { .. })),
        state: s.state,
    }
}

/// Whether `labels` match `selector`: every `matchLabels` pair and every `matchExpressions`
/// requirement [label-selector].
///
/// [label-selector]: https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#label-selectors
fn selects(selector: &LabelSelector, labels: Option<&BTreeMap<String, String>>) -> bool {
    let get = |key: &str| labels.and_then(|l| l.get(key));
    selector.match_labels.iter().all(|(k, v)| get(k) == Some(v))
        && selector.match_expressions.iter().all(|r| {
            let value = get(&r.key);
            match r.operator {
                SelectorOperator::In => value.is_some_and(|v| r.values.contains(v)),
                SelectorOperator::NotIn => value.is_none_or(|v| !r.values.contains(v)),
                SelectorOperator::Exists => value.is_some(),
                SelectorOperator::DoesNotExist => value.is_none(),
            }
        })
}

/// Whether the cluster's `HelmChartConfig` CRD has `spec.values` in a schema it serves.
async fn config_has_values(cluster: &dyn Cluster) -> Result<bool, ApiError> {
    let name = format!(
        "{}.{}",
        HelmChartConfig::URL_PATH_SEGMENT,
        HelmChartConfig::GROUP
    );
    let crd: Option<CustomResourceDefinition> = cluster
        .find_object(&ResourceRef::of::<CustomResourceDefinition>(), None, &name)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("CustomResourceDefinition {name}"))))?
        .and_then(|o| o.try_parse().ok());
    Ok(crd.is_some_and(|crd| {
        crd.spec.versions.iter().filter(|v| v.served).any(|v| {
            v.schema
                .as_ref()
                .and_then(|s| s.open_api_v3_schema.as_ref())
                .and_then(|s| s.properties.as_ref()?.get("spec")?.properties.as_ref())
                .is_some_and(|p| p.contains_key("values"))
        })
    }))
}

/// The body of an apply as `field_manager`. The apply of the person's layer is forced: the
/// person's values replace a value that another manager set at the same key. Zeabur's own apply
/// is forced when the person takes over its conflicts.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn apply_body(field_manager: &'static str, body: Value, force: bool) -> WriteBody {
    if field_manager == FIELD_MANAGER && !force {
        WriteBody::Apply(body)
    } else {
        WriteBody::ApplyAs {
            field_manager,
            object: body,
            force: true,
        }
    }
}

/// The fields of `found` that another manager owns with another value than `body`, from a dry
/// run of Zeabur's apply: kube-apiserver refuses it with `409 Conflict` and a
/// `FieldManagerConflict` cause for each field [k8s-conflict-error]. None when the dry run
/// passes or fails for another reason, which the apply's own dry run reports.
///
/// [k8s-conflict-error]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/conflict.go
#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
async fn conflicts(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
    body: &DynamicObject,
    found: Option<&DynamicObject>,
) -> Result<Vec<FieldConflict>, ApiError> {
    let body = serde_json::to_value(body)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    let write = WriteRequest {
        target: target.clone(),
        body: WriteBody::Apply(body.clone()),
        dry_run: true,
    };
    let Err(ClusterError::Status(status)) = cluster.write(&write).await else {
        return Ok(Vec::new());
    };
    // A Secret's values are not shown.
    let shown = target.kind != Secret::KIND;
    let found = found
        .filter(|_| shown)
        .and_then(|f| serde_json::to_value(f).ok());
    let body = shown.then_some(body);
    let yaml_at = |object: Option<&Value>, field: &str| {
        object
            .and_then(|o| field_value(o, field))
            .and_then(crate::writes::yaml)
    };
    Ok(status
        .causes()
        .iter()
        .filter(|c| status.code == 409 && c.reason == "FieldManagerConflict")
        .filter_map(|c| {
            let manager = conflict_manager(&c.message)?;
            Some(FieldConflict {
                field: c.field.clone(),
                now: yaml_at(found.as_ref(), &c.field),
                zeabur: yaml_at(body.as_ref(), &c.field),
                controller: zeabur_plan::fields::reapplying_tool(&manager).is_some(),
                manager,
            })
        })
        .collect())
}

/// The manager a conflict's message names, the Go-quoted string after `conflict with`, as in
/// `conflict with "kubectl" using v1` [k8s-conflict-error].
///
/// [k8s-conflict-error]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/conflict.go
fn conflict_manager(message: &str) -> Option<String> {
    let quoted = message.strip_prefix("conflict with ")?;
    let mut end = None;
    let mut escaped = false;
    for (i, c) in quoted.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    serde_json::from_str(quoted.get(..=end?)?).ok()
}

/// The value at `field` of `object`, a path as kube-apiserver prints it: `.name` for a field,
/// `[key="value",…]` for the item of a list with those keys, `[="value"]` for the item of a
/// set, `[0]` for an index [smd-path]. A field name can hold dots, as a label's does, so the
/// longest name the mapping has wins. `None` when the path is not in the object.
///
/// [smd-path]: https://github.com/kubernetes-sigs/structured-merge-diff/blob/master/fieldpath/element.go
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a conflict names a field path into an object of any kind"
)]
fn field_value<'a>(object: &'a Value, field: &str) -> Option<&'a Value> {
    if field.is_empty() {
        return Some(object);
    }
    if let Some(rest) = field.strip_prefix('.') {
        let map = object.as_object()?;
        let (name, value) = map
            .iter()
            .filter(|(name, _)| {
                rest.strip_prefix(name.as_str())
                    .is_some_and(|after| after.is_empty() || after.starts_with(['.', '[']))
            })
            .max_by_key(|(name, _)| name.len())?;
        return field_value(value, rest.get(name.len()..)?);
    }
    let rest = field.strip_prefix('[')?;
    let close = item_end(rest)?;
    let (selector, after) = (rest.get(..close)?, rest.get(close + 1..)?);
    let items = object.as_array()?;
    let item = if let Some(value) = selector.strip_prefix('=') {
        let value: Value = serde_json::from_str(value).ok()?;
        items.iter().find(|i| **i == value)?
    } else if let Ok(index) = selector.parse::<usize>() {
        items.get(index)?
    } else {
        let keys = split_keys(selector)?;
        items
            .iter()
            .find(|i| keys.iter().all(|(k, v)| i.get(k) == Some(v)))?
    };
    field_value(item, after)
}

/// Where the selector of a list item ends: its `]`, outside a quoted value.
fn item_end(selector: &str) -> Option<usize> {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in selector.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ']' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}

/// The keys of a list item's selector, `name="a",port=80`.
#[expect(
    clippy::disallowed_types,
    reason = "a conflict names a field path into an object of any kind"
)]
fn split_keys(selector: &str) -> Option<Vec<(&str, Value)>> {
    let mut keys = Vec::new();
    let mut rest = selector;
    while !rest.is_empty() {
        let (key, value) = rest.split_once('=')?;
        let mut stream = serde_json::Deserializer::from_str(value).into_iter::<Value>();
        let parsed = stream.next()?.ok()?;
        let used = stream.byte_offset();
        keys.push((key, parsed));
        rest = value.get(used..)?;
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
    Some(keys)
}

/// The request takes over every field of `conflicts` on `target`.
fn takes_over(taken: &[TakeOver], target: &ObjectTarget, conflicts: &[FieldConflict]) -> bool {
    taken
        .iter()
        .filter(|t| {
            t.kind == target.kind
                && t.name == target.name
                && t.namespace.as_deref() == target.namespace()
        })
        .any(|t| conflicts.iter().all(|c| t.fields.contains(&c.field)))
}

/// Why a step fails on the fields another manager owns.
fn conflict_message(target: &ObjectTarget, conflicts: &[FieldConflict]) -> String {
    let fields: Vec<String> = conflicts
        .iter()
        .map(|c| format!("{} ({})", c.field, c.manager))
        .collect();
    format!(
        "Other field managers own fields of {} {} with other values: {}. Take the fields over \
         to write it.",
        target.kind,
        target.name,
        fields.join(", "),
    )
}

/// Whether `desired` sets a label that `found` lacks or holds with another value.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn relabels(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let found = found.metadata.labels.as_ref();
    desired
        .metadata
        .labels
        .iter()
        .flatten()
        .any(|(key, value)| found.and_then(|l| l.get(key)) != Some(value))
}

/// What kube-apiserver warns about applying `body` to `target`, from a dry run; none when it
/// refuses, which the apply's own dry run reports. The dry run is forced, so a field another
/// manager owns does not hide the warnings of a write the person may take over.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
async fn warnings(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
    body: &DynamicObject,
) -> Result<Vec<String>, ApiError> {
    let body = serde_json::to_value(body)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    let dry_run = send(
        cluster,
        target.clone(),
        apply_body(FIELD_MANAGER, body, true),
        true,
        Denied::new(
            "patch",
            &target.resource().group,
            &target.plural,
            target.namespace(),
            Some(&target.name),
        ),
    )
    .await;
    Ok(match dry_run {
        Ok(written) => written.warnings,
        Err(_refused) => Vec::new(),
    })
}

/// What a step writes, as the review shows it: a Secret without its values.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn view(
    object: &DynamicObject,
    target: Option<&ObjectTarget>,
    namespace: Option<&str>,
) -> ObjectWrite {
    let mut shown = object.clone();
    if kind(object) == Secret::KIND {
        shown.data.as_object_mut().map(|o| o.remove("data"));
    }
    let object = &shown;
    ObjectWrite {
        op: WriteOp::Apply,
        kind: kind(object).to_owned(),
        name: object.metadata.name.clone().unwrap_or_default(),
        namespace: target
            .and_then(ObjectTarget::namespace)
            .or(namespace)
            .filter(|n| !n.is_empty())
            .map(str::to_owned),
        yaml: serde_json::to_value(object)
            .ok()
            .as_ref()
            .and_then(crate::writes::yaml),
        warnings: Vec::new(),
        conflicts: Vec::new(),
        take_over: false,
    }
}

/// An object Zeabur wrote for `component`, typed; `None` when there is none.
async fn find<
    K: zeabur_kube::k8s_openapi::Resource + kube::Resource + serde::de::DeserializeOwned,
>(
    cluster: &dyn Cluster,
    namespace: Option<&str>,
    name: &str,
    component: &str,
) -> Result<Option<K>, ApiError> {
    let found = cluster
        .find_object(&ResourceRef::of::<K>(), namespace, name)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("{} {name}", K::KIND))))?;
    Ok(found
        .filter(|o| ours(&o.metadata, component))
        .and_then(|o| o.try_parse().ok()))
}

/// The values of the Secret Zeabur wrote for `component`, read only to keep them: Zeabur reads
/// Secrets without their values otherwise.
async fn our_secret(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
    component: &str,
) -> Result<Option<BTreeMap<String, Vec<u8>>>, ApiError> {
    if find::<Secret>(cluster, Some(namespace), name, component)
        .await?
        .is_none()
    {
        return Ok(None);
    }
    cluster
        .reveal_secret(namespace, name)
        .await
        .map(Some)
        .map_err(|e| ApiError::from(e.into_problem(&format!("Secret {name}"))))
}

/// A refusal of the engine, with what to do about it in place of the kind's "correct the
/// fields".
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
        Refusal::PackagedChartVersion {
            component, catalog, ..
        } => {
            let major = catalog.split('.').next().unwrap_or(catalog);
            (
                format!(
                    "Upgrade the cluster to a release whose packaged {component} uses chart {major}.x, or turn off the packaged {component} so Zeabur installs it from Zeabur Catalog."
                ),
                Message::new("problem.invalid.fix.componentPackagedChart")
                    .with("major", major)
                    .with("component", component),
            )
        }
    };
    problem.fix_for_occasion(fix, key);
    ApiError::from(problem)
}

/// Puts the values of a Secret Zeabur wrote for `component` into `found`, which is read without
/// them, so that the plan compares them with the desired ones.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
async fn with_secret_values(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
    component: &str,
    found: &mut DynamicObject,
) -> Result<(), ApiError> {
    if target.kind == Secret::KIND
        && let Some(namespace) = target.namespace()
        && let Some(values) = our_secret(cluster, namespace, &target.name, component).await?
        && let Some(fields) = found.data.as_object_mut()
    {
        let values: BTreeMap<String, ByteString> = values
            .into_iter()
            .map(|(k, v)| (k, ByteString(v)))
            .collect();
        fields.insert(
            "data".to_owned(),
            serde_json::to_value(values).unwrap_or_default(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{conflict_manager, field_value};

    #[test]
    fn a_conflicts_field_finds_its_value_in_mappings_lists_and_dotted_names() {
        let object = json!({
            "metadata": {"labels": {"app.kubernetes.io/name": "a", "app": "b"}},
            "spec": {
                "containers": [{"name": "web", "image": "nginx"}, {"name": "x", "image": "y"}],
                "ports": [{"port": 80, "protocol": "TCP", "name": "http"}],
                "finalizers": ["one", "two"],
            },
        });
        let at = |field| field_value(&object, field).cloned();
        assert_eq!(
            at(".metadata.labels.app.kubernetes.io/name"),
            Some(json!("a"))
        );
        assert_eq!(at(".metadata.labels.app"), Some(json!("b")));
        assert_eq!(
            at(".spec.containers[name=\"web\"].image"),
            Some(json!("nginx"))
        );
        assert_eq!(
            at(".spec.ports[port=80,protocol=\"TCP\"].name"),
            Some(json!("http"))
        );
        assert_eq!(at(".spec.finalizers[=\"two\"]"), Some(json!("two")));
        assert_eq!(at(".spec.containers[1].name"), Some(json!("x")));
        assert_eq!(at(".spec.missing"), None);
    }

    #[test]
    fn a_conflicts_message_names_its_manager() {
        assert_eq!(
            conflict_manager("conflict with \"kubectl\" using v1"),
            Some("kubectl".to_owned())
        );
        assert_eq!(
            conflict_manager("conflict with \"helm-controller\""),
            Some("helm-controller".to_owned())
        );
        assert_eq!(conflict_manager("something else"), None);
    }
}
