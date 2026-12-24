//! The kinds a person may create in a project, for writing objects as YAML.
//!
//! `GET /projects/{p}/creatable` asks discovery which resources the cluster serves and keeps the
//! namespaced kinds that can be created, read and listed, leaving out what controllers generate
//! and events. Each carries an `access` hint: denied when the project is read-only for the person
//! ([`zeabur_kube::AccessRules::read_only`]), unknown otherwise; the plan's dry run is what
//! decides. The cluster-scoped kinds are named too, so a client can say why one is refused before
//! planning.

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::ServedResource;
use zeabur_model::AccessReview;

use super::objects::GENERATED;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// A kind that can be created in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatableKind {
    /// The API group; empty for the core group.
    pub group: String,
    /// The preferred version.
    pub version: String,
    /// The plural resource name.
    pub resource: String,
    /// The kind.
    pub kind: String,
    /// Not one of Kubernetes' own groups: a custom resource, or an extension API.
    pub custom: bool,
    /// Whether the person may create it: denied in a read-only project, else unknown.
    pub access: AccessReview,
}

/// What can be created in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatableList {
    /// The namespaced kinds, by group then kind.
    pub items: Vec<CreatableKind>,
}

fn creatable(served: &ServedResource) -> bool {
    let can = |verb: &str| served.verbs.iter().any(|v| v == verb);
    served.namespaced
        && can("create")
        && can("get")
        && can("list")
        && !GENERATED.contains(&(served.group.as_str(), served.resource.as_str()))
        && served.group != "metrics.k8s.io"
        && !(served.group.is_empty() && served.resource == "events")
}

fn custom(group: &str) -> bool {
    !matches!(group, "" | "apps" | "batch" | "autoscaling" | "policy")
        && !group.ends_with(".k8s.io")
}

/// The kinds the person may create in a project, each with an access hint.
#[utoipa::path(get, path = "/api/v1/projects/{project}/creatable", tag = "resources", operation_id = "listCreatable",
    params(("project" = crate::rules::ProjectName, Path)),
    responses((status = 200, body = CreatableList), Problems<403>))]
pub(crate) async fn list(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<CreatableList>, ApiError> {
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?;
    let access = match cluster.access_rules(&project).await.map(|r| r.read_only()) {
        Ok(Some(true)) => AccessReview::denied(),
        _ => AccessReview::default(),
    };
    let mut items: Vec<CreatableKind> = served
        .iter()
        .filter(|s| creatable(s))
        .map(|s| CreatableKind {
            group: s.group.clone(),
            version: s.version.clone(),
            resource: s.resource.clone(),
            kind: s.kind.clone(),
            custom: custom(&s.group),
            access: access.clone(),
        })
        .collect();
    items.sort_by(|a, b| (&a.group, &a.kind).cmp(&(&b.group, &b.kind)));
    Ok(Json(CreatableList { items }))
}
