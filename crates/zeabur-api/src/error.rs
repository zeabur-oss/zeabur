//! Problems as HTTP responses.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use utoipa::openapi::content::ContentBuilder;
use utoipa::openapi::response::{Response as ResponseDoc, ResponseBuilder};
use utoipa::openapi::{Ref, RefOr};
use utoipa::{IntoResponses, ToSchema};
use zeabur_core::problem::{Denied, Kind, MEDIA_TYPE, Problem, Status};
use zeabur_kube::{ClusterError, ResourceRef};
use zeabur_modules::changes::NoChange;

use crate::extract::Json;

/// A [`Problem`] as an `application/problem+json` response.
///
/// When kube-apiserver asked clients to wait (`429` or `503` with `retryAfterSeconds`), the
/// response carries the same `Retry-After` (see [`Problem::retry_after`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError(pub Box<Problem>);

impl From<Problem> for ApiError {
    fn from(problem: Problem) -> Self {
        Self(Box::new(problem))
    }
}

impl From<Box<Problem>> for ApiError {
    fn from(problem: Box<Problem>) -> Self {
        Self(problem)
    }
}

impl From<zeabur_catalog_engine::plan::HoldsError> for ApiError {
    fn from(error: zeabur_catalog_engine::plan::HoldsError) -> Self {
        use zeabur_catalog_engine::plan::HoldsError;
        let detail = match error {
            HoldsError::Spec { name, .. } => {
                format!("Cannot read the spec of HelmChartConfig {name}.")
            }
            HoldsError::FieldsV1 { name, manager, .. } => {
                format!("Cannot read the managed fields of {manager} in {name}.")
            }
        };
        Problem::new(Kind::ClusterError, detail).into()
    }
}

impl From<NoChange> for ApiError {
    fn from(none: NoChange) -> Self {
        match none {
            NoChange::Refused(detail) => invalid(detail),
            NoChange::Unwritten { what, error } => unwritten(&what, &error),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status =
            StatusCode::from_u16(self.0.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let retry_after = self.0.retry_after();
        let mut response = (status, Json(*self.0)).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(MEDIA_TYPE));
        if let Some(seconds) = retry_after {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

/// The `STATUS` response of a `#[utoipa::path]`, as an `application/problem+json` [`Problem`].
///
/// Write `responses(Problems<403>, Problems<404>)` for the standard problems of a route; a
/// response only one route returns stays written at that route.
pub(crate) struct Problems<const STATUS: u16>;

impl<const STATUS: u16> IntoResponses for Problems<STATUS> {
    fn responses() -> std::collections::BTreeMap<String, RefOr<ResponseDoc>> {
        let schema = Ref::from_schema_name(Problem::name());
        let content = ContentBuilder::new().schema(Some(schema)).build();
        let response = ResponseBuilder::new().content(MEDIA_TYPE, content).build();
        [(STATUS.to_string(), RefOr::T(response))].into()
    }
}

/// The problem for a read of `what` that failed; on a `403` it also names the read that was
/// refused (`denied`), as a refused write does.
///
/// `read` is the request as Zeabur made it, built with [`list_read`] or [`get_read`]:
/// kube-apiserver's answer does not name the verb, and its message is not an interface (see
/// [`Denied`]).
pub(crate) fn read_problem(error: ClusterError, what: &str, read: Denied) -> ApiError {
    let mut problem = error.into_problem(what);
    if problem.kind == Kind::Forbidden {
        problem.deny(read);
    }
    ApiError::from(problem)
}

/// What was asked cannot be done, as `detail` says.
pub(crate) fn invalid(detail: impl Into<String>) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

/// A `404`: `project` has no `what` that the person can see.
pub(crate) fn missing(project: &str, what: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!("Project {project} has no {what}, or you cannot see it."),
    ))
}

/// Why something in the cluster did not read.
pub(crate) fn unread(status: Status) -> ApiError {
    ApiError::from(Problem::new(
        Kind::from_status(&status.reason, status.code),
        status.message,
    ))
}

/// The `what` of a change does not read or write as JSON.
pub(crate) fn unwritten(what: &str, error: &serde_json::Error) -> ApiError {
    ApiError::from(Problem::new(
        Kind::Internal,
        format!("Zeabur could not write the {what}: {error}"),
    ))
}

/// `object` as JSON, for the body of a write.
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
pub(crate) fn to_json(object: &impl serde::Serialize) -> Result<serde_json::Value, ApiError> {
    serde_json::to_value(object).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not write an object as JSON: {e}"),
        ))
    })
}

/// `denied`, which a `SelfSubjectAccessReview` answered no to before Zeabur sent it, about
/// `what`.
pub(crate) fn review_refusal(what: &str, denied: Denied) -> ApiError {
    let mut problem = Problem::new(
        Kind::Forbidden,
        format!("The cluster does not let you open {what}."),
    );
    problem.deny(denied);
    ApiError::from(problem)
}

/// A `list` of `resource` in `group` (empty for the core group), in `namespace` or, when that is
/// `None`, across the cluster.
pub(crate) fn list_read(group: &str, resource: &str, namespace: Option<&str>) -> Denied {
    Denied::new("list", group, resource, namespace, None)
}

/// A `list` of the built-in kind `K`, in `namespace` or, when that is `None`, across the cluster.
pub(crate) fn list_of<K: zeabur_kube::k8s_openapi::Resource>(namespace: Option<&str>) -> Denied {
    ResourceRef::of::<K>().listed_in(namespace)
}

/// A `get` of the object `name`; a subresource is part of `resource` (`pods/log`), as RBAC rules
/// and `kubectl auth can-i` write it [k8s-subresource].
///
/// [k8s-subresource]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#referring-to-resources
pub(crate) fn get_read(group: &str, resource: &str, namespace: Option<&str>, name: &str) -> Denied {
    Denied::new("get", group, resource, namespace, Some(name))
}

/// The read refused when a project's objects are refused as a whole: `zeabur-kube` answers with
/// kube-apiserver's first refusal, and that is always the first kind it reads, Deployments, since
/// the whole is refused only when every kind is.
pub(crate) fn project_read(project: &str) -> Denied {
    list_read("apps", "deployments", Some(project))
}

/// The cluster-wide `list` an unreadable kind names, from its key (`deployments.apps`, `nodes`).
pub(crate) fn list_read_of_key(key: &str) -> Denied {
    let (resource, group) = key.split_once('.').unwrap_or((key, ""));
    list_read(group, resource, None)
}

#[cfg(test)]
mod tests {
    use zeabur_core::problem::{Denied, Kind, Status};
    use zeabur_kube::ClusterError;

    use super::{ApiError, get_read, list_read, list_read_of_key, read_problem};

    #[test]
    fn unreadable_chart_settings_name_the_object_without_echoing_the_value() {
        let error = ApiError::from(zeabur_catalog_engine::plan::HoldsError::Spec {
            name: "traefik".to_owned(),
            message: "invalid value: private setting".to_owned(),
        });
        assert_eq!(error.0.kind, Kind::ClusterError);
        assert!(error.0.detail.contains("traefik"));
        assert!(!error.0.detail.contains("private setting"));
    }

    fn forbidden() -> ClusterError {
        ClusterError::Status(Status::new(403, "Forbidden", "no"))
    }

    fn denied(read: Denied) -> Option<Denied> {
        read_problem(forbidden(), "it", read).0.denied
    }

    #[test]
    fn a_403_on_a_list_in_a_namespace_names_the_list() {
        assert_eq!(
            denied(list_read("", "configmaps", Some("shop"))),
            Some(Denied {
                verb: "list".to_owned(),
                group: String::new(),
                resource: "configmaps".to_owned(),
                name: None,
                namespace: Some("shop".to_owned()),
            })
        );
    }

    #[test]
    fn a_403_on_one_object_names_it() {
        assert_eq!(
            denied(get_read("", "pods/log", Some("shop"), "web-1")),
            Some(Denied {
                verb: "get".to_owned(),
                group: String::new(),
                resource: "pods/log".to_owned(),
                name: Some("web-1".to_owned()),
                namespace: Some("shop".to_owned()),
            })
        );
    }

    #[test]
    fn a_403_on_a_cluster_scoped_list_names_no_namespace() {
        let expected = Some(Denied {
            verb: "list".to_owned(),
            group: "apiextensions.k8s.io".to_owned(),
            resource: "customresourcedefinitions".to_owned(),
            name: None,
            namespace: None,
        });
        assert_eq!(
            denied(list_read(
                "apiextensions.k8s.io",
                "customresourcedefinitions",
                None
            )),
            expected
        );
        assert_eq!(
            denied(list_read_of_key(
                "customresourcedefinitions.apiextensions.k8s.io"
            )),
            expected
        );
        assert_eq!(
            denied(list_read_of_key("nodes")).map(|d| (d.group, d.resource)),
            Some((String::new(), "nodes".to_owned()))
        );
    }

    #[test]
    fn other_failures_name_no_read() {
        for error in [
            ClusterError::Status(Status::new(404, "NotFound", "gone")),
            ClusterError::Transport("reset".to_owned()),
        ] {
            let problem = read_problem(error, "it", list_read("", "pods", None)).0;
            assert_ne!(problem.kind, Kind::Forbidden);
            assert_eq!(problem.denied, None);
        }
    }
}
