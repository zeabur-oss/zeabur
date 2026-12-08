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
use zeabur_core::names::{LABEL_PROJECT, MANAGE_VERB, is_system_namespace};
use zeabur_core::problem::{Denied, Problem};
use zeabur_kube::{
    AccessRules, Cluster, ClusterError, ObjectTarget, ResourceRef, WriteBody, WriteRequest,
};
use zeabur_model::{
    AccessReview, ObjectReference, PodSecurityLevel, ProjectBuildLimits, ProjectDetails,
};

use crate::account::{AccountRole, role};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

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
    /// Kubernetes keeps it for itself (`kube-` prefix); it cannot be adopted.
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
    /// limits needs the same.
    pub can_adopt: AccessReview,
    /// The Pod Security level enforced in it, its `pod-security.kubernetes.io/enforce` label;
    /// absent when the label is not set, and the cluster's default applies, or names no level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pod_security: Option<PodSecurityLevel>,
    /// Your role in the project, from your rights there; absent when they could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<AccountRole>,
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
    let deleting = deleting::read(cluster.as_ref(), &project, &namespace).await;
    let capacity = super::writes::node_capacity(cluster.as_ref()).await;
    let metadata = namespace.metadata;
    let guarded = state.settings.identity.project_roles;
    let read_only = rules.as_ref().ok().and_then(AccessRules::read_only);
    let get = |resource: &str| Denied::new("get", "", resource, Some(&project), None);
    let (logs, secrets) = (get("pods/log"), get("secrets"));
    let ((can_change, can_adopt), logs, secrets, role) = futures_util::join!(
        rights(cluster.as_ref(), &project, guarded),
        cluster.review_access(&logs),
        cluster.review_access(&secrets),
        role(cluster.as_ref(), &project, read_only),
    );
    Ok(Json(ProjectNamespace {
        origin: ObjectReference::complete("v1", "Namespace", None, &project),
        adopted: metadata
            .labels
            .as_ref()
            .is_some_and(|labels| labels.contains_key(LABEL_PROJECT)),
        system: is_system_namespace(&project),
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
        role,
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
pub(crate) async fn rights(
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

/// Moves the Pod Security `warn` label of every project namespace from `baseline` to
/// `restricted`, as a new project has it; returns the namespaces changed.
///
/// With it, the dry runs of a project's plans return kube-apiserver's warning for a workload that
/// breaks `restricted` (`zeabur_plan::project_namespace`). Zeabur wrote `baseline` before; a
/// namespace with any other value, or none, is left as it is. Each patch tests the old value
/// first, so a label changed since the list is not overwritten.
///
/// # Errors
///
/// The first list or patch that fails.
pub async fn warn_restricted(cluster: &dyn Cluster) -> Result<Vec<String>, ClusterError> {
    let baseline = PodSecurityLevel::Baseline.as_str();
    // RFC 6901: `/` in a key is `~1`.
    let path = format!(
        "/metadata/labels/{}",
        PodSecurityLevel::WARN.replace('/', "~1")
    );
    let mut changed = Vec::new();
    for namespace in cluster.namespaces().await? {
        let labels = namespace.metadata.labels.unwrap_or_default();
        let Some(name) = namespace.metadata.name else {
            continue;
        };
        let warns = labels.get(PodSecurityLevel::WARN).map(String::as_str);
        if !labels.contains_key(LABEL_PROJECT) || warns != Some(baseline) {
            continue;
        }
        let request = WriteRequest {
            target: ObjectTarget {
                api_version: "v1".to_owned(),
                kind: "Namespace".to_owned(),
                plural: "namespaces".to_owned(),
                namespace: String::new(),
                name: name.clone(),
            },
            body: WriteBody::JsonPatch(serde_json::json!([
                {"op": "test", "path": path, "value": baseline},
                {"op": "replace", "path": path,
                 "value": PodSecurityLevel::Restricted.as_str()},
            ])),
            dry_run: false,
        };
        cluster.write(&request).await?;
        changed.push(name);
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::warn_restricted;

    const WARN: &str = "pod-security.kubernetes.io/warn";

    fn namespace(name: &str, labels: &serde_json::Value) -> Namespace {
        serde_json::from_value(json!({"metadata": {"name": name, "resourceVersion": "1",
            "labels": labels}}))
        .unwrap()
    }

    #[tokio::test]
    async fn only_projects_that_zeabur_labelled_baseline_move_to_restricted() {
        let cluster = MemoryCluster::new(State {
            namespaces: vec![
                namespace(
                    "old",
                    &json!({"zeabur.com/project": "true", WARN: "baseline"}),
                ),
                namespace(
                    "chosen",
                    &json!({"zeabur.com/project": "true", WARN: "privileged"}),
                ),
                namespace("unset", &json!({"zeabur.com/project": "true"})),
                namespace("other", &json!({WARN: "baseline"})),
            ],
            ..State::default()
        });
        assert_eq!(warn_restricted(&cluster).await.unwrap(), ["old"]);
        let warns: BTreeMap<String, Option<String>> = cluster
            .inspect(|s| {
                s.namespaces
                    .iter()
                    .map(|n| {
                        let labels = n.metadata.labels.clone().unwrap_or_default();
                        (n.metadata.name.clone().unwrap(), labels.get(WARN).cloned())
                    })
                    .collect()
            })
            .unwrap();
        assert_eq!(warns["old"].as_deref(), Some("restricted"));
        assert_eq!(warns["chosen"].as_deref(), Some("privileged"));
        assert_eq!(warns["unset"], None);
        assert_eq!(warns["other"].as_deref(), Some("baseline"));
        assert_eq!(
            warn_restricted(&cluster).await.unwrap(),
            Vec::<String>::new()
        );
    }
}
