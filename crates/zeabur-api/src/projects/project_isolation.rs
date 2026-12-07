//! The changes that isolate a project and let other projects in, as the network settings plan
//! them. Each answer is the changes to plan; nothing is written, and the plan checks the rights.
//!
//! - `GET /projects/{p}/network-policy/isolate`: create the project's own policy.
//! - `GET /projects/{p}/network-policy/allow?from=`: create the policy that lets the namespace
//!   `from` reach every pod of the project.
//! - `GET /projects/{p}/network-policy/disallow?policy=`: delete that policy.

use axum::extract::RawQuery;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_model::kernel::dns::{is_dns_label, is_dns_subdomain};
use zeabur_model::kernel::isolation::{allow_from, project_policy};
use zeabur_plan::{Change, ResourceRef};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// The changes to plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IsolationChanges {
    /// One change.
    pub changes: Vec<Change>,
}

/// The query of [`allow`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct AllowQuery {
    /// The namespace to let in.
    from: String,
}

/// The query of [`disallow`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct DisallowQuery {
    /// The policy that lets a namespace in.
    policy: String,
}

fn refused(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

fn query_value(query: Option<&str>, key: &str) -> String {
    form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(name, _)| name == key)
        .map_or_else(String::new, |(_, value)| value.into_owned())
}

fn policies() -> ResourceRef {
    ResourceRef {
        group: "networking.k8s.io".to_owned(),
        version: "v1".to_owned(),
        resource: "networkpolicies".to_owned(),
    }
}

/// The policy that stops other projects from reaching the project's pods, to plan as a new object
/// (`create`). Nothing is written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/network-policy/isolate", tag = "projects",
    operation_id = "getIsolationChanges",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = IsolationChanges)))]
pub(crate) async fn isolate(
    _person: Person,
    Path(project): Path<String>,
) -> Json<IsolationChanges> {
    Json(IsolationChanges {
        changes: vec![Change::Create {
            object: serde_json::to_value(project_policy(&project)).unwrap_or_default(),
            yaml: None,
        }],
    })
}

/// The policy that lets every pod of the namespace `from` reach every pod of the project, to plan
/// as a new object (`create`). Nothing is written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/network-policy/allow", tag = "projects",
    operation_id = "getAllowChanges",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           AllowQuery),
    responses((status = 200, body = IsolationChanges), Problems<422>))]
pub(crate) async fn allow(
    _person: Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<IsolationChanges>, ApiError> {
    let from = query_value(query.as_deref(), "from");
    if !is_dns_label(&from) || from == project {
        return Err(refused(format!(
            "{from:?} is not the name of another namespace."
        )));
    }
    Ok(Json(IsolationChanges {
        changes: vec![Change::Create {
            object: serde_json::to_value(allow_from(&project, &from)).unwrap_or_default(),
            yaml: None,
        }],
    }))
}

/// Deletes the policy that lets a namespace in, to plan as a `delete`. Nothing is written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/network-policy/disallow", tag = "projects",
    operation_id = "getDisallowChanges",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           DisallowQuery),
    responses((status = 200, body = IsolationChanges), Problems<422>))]
pub(crate) async fn disallow(
    _person: Person,
    Path(_project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<IsolationChanges>, ApiError> {
    let policy = query_value(query.as_deref(), "policy");
    if !is_dns_subdomain(&policy) {
        return Err(refused(format!("{policy:?} is not the name of a policy.")));
    }
    Ok(Json(IsolationChanges {
        changes: vec![Change::Delete {
            resource: policies(),
            name: policy,
            resource_version: None,
            owned: false,
            with: None,
        }],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_up_in_the_query() {
        assert_eq!(query_value(Some("from=blog&x=1"), "from"), "blog");
        assert_eq!(query_value(None, "from"), "");
    }
}
