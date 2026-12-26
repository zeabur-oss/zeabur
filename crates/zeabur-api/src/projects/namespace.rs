//! A project's Namespace: whether it is adopted, its details, and whether the person may change
//! them.
//!
//! Adopting, letting go and the details are changes like any other (`Adopt`, `Unadopt` and
//! `Details`, planned and applied by the write endpoints). What this endpoint adds is a hint,
//! before anything is planned, of whether the person may patch the Namespace, so an interface
//! can show the details read-only and say which right to ask for instead of offering a change
//! that kube-apiserver would refuse.
//!
//! # Who may patch a Namespace
//!
//! kube-apiserver authorises a request for `/api/v1/namespaces/{name}` as one in namespace
//! `name` ([requestinfo]): RBAC rules from the ClusterRoleBindings and from the RoleBindings of
//! that namespace apply. One `SelfSubjectAccessReview` for `patch` on this Namespace answers it
//! [k8s-ssar]; when the review fails, the answer is `unknown` and the apply's dry run decides.
//!
//! # Read-only
//!
//! A project is read-only when the namespace's `SelfSubjectRulesReview` [k8s-ssar] has no write
//! verb on any resource. An incomplete review (another authorizer, such as a webhook, may allow
//! more) gives unknown.
//!
//! RBAC cannot limit a patch to some labels: a rule names verbs, resources and object names,
//! never fields [k8s-rbac-names]. So the right to adopt a namespace is also the right to change
//! its other labels, such as the Pod Security Admission levels `pod-security.kubernetes.io/*`
//! [k8s-psa-labels]; the interface says so when it asks for the right. Lowering the project's
//! level for a service that runs as root is such a change, so it needs the same right.
//!
//! With the member roles, Developers may patch their project's Namespace, and the chart's
//! admission policy (`deploy/chart/zeabur/templates/namespace-policy.yaml`) keeps such a patch to
//! the details unless the person may also [`MANAGE_VERB`] it. Adopting and letting go change a
//! label, so there they also need that verb.
//!
//! [requestinfo]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/request/requestinfo.go
//! [k8s-ssar]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/#checking-api-access
//! [k8s-rbac-names]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#referring-to-resources
//! [k8s-psa-labels]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces

mod deleting;

use axum::extract::State;
pub(crate) use deleting::held_objects;
pub use deleting::{HeldObject, ProjectDeleting, RemainingContent, RemainingFinalizer};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_BASELINE, LABEL_PROJECT, MANAGE_VERB, never_a_project};
use zeabur_core::problem::{Denied, Problem};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{AccessRules, Cluster, ResourceRef};
use zeabur_model::{
    AccessReview, ObjectReference, PodSecurityLevel, ProjectBuildLimits, ProjectDetails,
};

use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::settings::Settings;

/// A project's Namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectNamespace {
    /// The Namespace.
    pub origin: ObjectReference,
    /// Its name.
    pub name: String,
    /// It carries Zeabur's project label.
    pub adopted: bool,
    /// It holds the cluster's own components: Kubernetes' (`kube-` prefix), Zeabur's, or a
    /// platform component's (label `zeabur.com/platform`).
    pub system: bool,
    /// The name, description and icon given to it.
    #[serde(flatten)]
    pub details: ProjectDetails,
    /// The memory and CPU limits of one build, when the project sets them.
    #[serde(flatten)]
    pub build_limits: ProjectBuildLimits,
    /// The most memory a build limit may ask for, the largest allocatable memory of a node, in
    /// bytes; absent when the nodes could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_build_memory_bytes: Option<u64>,
    /// The most CPU a build limit may ask for, the largest allocatable CPU of a node, in
    /// millicores; absent when the nodes could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_build_cpu_millicores: Option<u64>,
    /// Whether the person may patch the Namespace: change its details.
    pub can_change: AccessReview,
    /// Whether the person may adopt it or let it go: patch it, and where the admission policy
    /// guards its labels, also `zeabur-manage` it. Changing its Pod Security level or its build
    /// limits needs the same. Nobody may adopt a namespace that never is a project, such as
    /// `kube-system`.
    pub can_adopt: AccessReview,
    /// The Pod Security level enforced in it, its `pod-security.kubernetes.io/enforce` label;
    /// absent when the label is not set, and the cluster's default applies, or names no level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pod_security: Option<PodSecurityLevel>,
    /// You may write nothing in the project: the namespace's rules review has no write verb.
    /// Absent when the review failed or is incomplete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    /// Whether you may read the pods' logs (`get` on `pods/log`), which a Viewer may not.
    pub can_read_logs: AccessReview,
    /// Whether you may read secret values (`get` on `secrets`), which a Viewer may not. A
    /// read-only project may still allow it.
    pub can_read_secrets: AccessReview,
    /// The chart's admission policy is installed: patching the Namespace without `zeabur-manage`
    /// changes only its details.
    pub labels_guarded: bool,
    /// The project is being deleted: what is left, and what holds it back. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleting: Option<ProjectDeleting>,
}

/// Whether the Namespace holds the cluster's own components and not a team's services.
pub(crate) fn holds_components(settings: &Settings, namespace: &ObjectMeta) -> bool {
    let name = namespace.name.as_deref().unwrap_or_default();
    never_a_project(name)
        || settings.own_namespaces().iter().any(|own| own == name)
        || namespace
            .labels
            .as_ref()
            .is_some_and(|l| l.get(LABEL_BASELINE).is_some_and(|v| v == "true"))
}

/// A project's Namespace: adopted or not, its details, and whether you may change them.
#[utoipa::path(get, path = "/api/v1/projects/{project}/namespace", tag = "projects",
    operation_id = "getProjectNamespace",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectNamespace),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectNamespace>, ApiError> {
    let resource = ResourceRef::new("", "v1", "namespaces", "Namespace");
    let what = format!("namespace {project}");
    let (namespace, rules) = futures_util::future::join(
        cluster.get_object(&resource, None, &project),
        cluster.access_rules(&project),
    )
    .await;
    let namespace = namespace
        .map_err(|e| read_problem(e, &what, get_read("", "namespaces", None, &project)))?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                zeabur_core::problem::Kind::NotFound,
                format!("There is no {what}."),
            ))
        })?;
    let deleting = deleting::read(cluster.as_ref(), &project, &namespace, (state.clock)()).await;
    let capacity = super::writes::node_capacity(cluster.as_ref()).await;
    let metadata = namespace.metadata;
    let system = holds_components(&state.settings, &metadata);
    let guarded = state.settings.identity.project_roles;
    let read_only = rules.as_ref().ok().and_then(AccessRules::read_only);
    let get = |resource: &str| Denied::new("get", "", resource, Some(&project), None);
    let (logs, secrets) = (get("pods/log"), get("secrets"));
    let ((can_change, can_adopt), logs, secrets) = futures_util::join!(
        rights(cluster.as_ref(), &project, guarded),
        cluster.review_access(&logs),
        cluster.review_access(&secrets),
    );
    let adopted = metadata
        .labels
        .as_ref()
        .is_some_and(|labels| labels.contains_key(LABEL_PROJECT));
    let can_adopt = if never_a_project(&project) && !adopted {
        AccessReview::denied()
    } else {
        can_adopt
    };
    Ok(Json(ProjectNamespace {
        origin: ObjectReference::complete("v1", "Namespace", None, &project),
        adopted,
        system,
        details: ProjectDetails::from_annotations(metadata.annotations.as_ref()),
        build_limits: ProjectBuildLimits::from_annotations(metadata.annotations.as_ref()),
        max_build_memory_bytes: capacity.map(|c| c.memory_bytes),
        max_build_cpu_millicores: capacity.map(|c| c.cpu_millicores),
        can_change,
        can_adopt,
        pod_security: metadata
            .labels
            .as_ref()
            .and_then(|labels| labels.get(PodSecurityLevel::ENFORCE))
            .and_then(|level| PodSecurityLevel::parse(level)),
        read_only,
        can_read_logs: logs.into(),
        can_read_secrets: secrets.into(),
        labels_guarded: guarded,
        deleting,
        name: project,
    }))
}

/// Whether the person may patch the Namespace `project` (change its details), and whether they
/// may adopt it or let it go: patch it, and where `guarded`, also [`MANAGE_VERB`] it.
async fn rights(
    cluster: &dyn Cluster,
    project: &str,
    guarded: bool,
) -> (AccessReview, AccessReview) {
    let review = |verb: &str| Denied::new(verb, "", "namespaces", Some(project), Some(project));
    let patch = review("patch");
    let (patch, manage) = futures_util::join!(cluster.review_access(&patch), async {
        if guarded {
            AccessReview::from(cluster.review_access(&review(MANAGE_VERB)).await)
        } else {
            AccessReview::allowed()
        }
    });
    let can_change = AccessReview::from(patch);
    (can_change.clone(), can_change.and(manage))
}
