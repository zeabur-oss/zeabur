//! A failed request or read, and the answer of an access review, as Kubernetes gives them.
//!
//! `meta/v1` `Status`, `StatusDetails` and `StatusCause` [api-conventions], and
//! `authorization.k8s.io/v1` `SubjectAccessReviewStatus`.
//!
//! A read that kube-apiserver refuses keeps its answer. A failure Zeabur finds itself (an absent
//! API, an operator's object that does not read) is built the way
//! `k8s.io/apimachinery/pkg/api/errors` builds it [apimachinery-errors], so a client reads both
//! the same way.
//!
//! [api-conventions]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md#response-status-kind
//! [apimachinery-errors]: https://github.com/kubernetes/apimachinery/blob/master/pkg/api/errors/errors.go

use serde::{Deserialize, Serialize};

use crate::kernel::denied::Denied;

/// A `meta/v1` `Status`: why a request or a read failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// HTTP status code.
    pub code: u16,
    /// Machine-readable reason (`Forbidden`, `NotFound`, `Invalid`, …).
    pub reason: String,
    /// What happened, as kube-apiserver wrote it.
    pub message: String,
    /// The object and the fields it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Box<StatusDetails>>,
    /// The request that was refused, which `meta/v1` `Status` has no field for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied: Option<Box<Denied>>,
}

/// A list that comes from one read: its items, or why it was not read. It is never empty because
/// the read failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Listed<T> {
    /// What the read gave.
    Items(Vec<T>),
    /// Why it was not read.
    Error(Status),
}

/// An object that comes from one read: its fields, or `error`, why it was not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Loaded<T> {
    /// Why it was not read.
    Error {
        /// kube-apiserver's answer.
        error: Status,
    },
    /// What the read gave.
    Value(T),
}

impl<T> Loaded<T> {
    /// What the read gave; `None` when it was not read.
    #[must_use]
    pub const fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Error { .. } => None,
        }
    }
}

impl<T> From<Result<T, Status>> for Loaded<T> {
    fn from(read: Result<T, Status>) -> Self {
        match read {
            Ok(value) => Self::Value(value),
            Err(error) => Self::Error { error },
        }
    }
}

// By hand: the derived schema copies the item's schema in instead of naming it, and the web then
// has no type for one item.
#[cfg(feature = "openapi")]
mod schema {
    use std::borrow::Cow;

    use utoipa::__dev::ComposeSchema;
    use utoipa::openapi::{ArrayBuilder, ObjectBuilder, OneOfBuilder, Ref, RefOr, Schema};
    use utoipa::{PartialSchema, ToSchema};

    use super::{Listed, Loaded, Status};

    impl<T: ToSchema> ComposeSchema for Listed<T> {
        fn compose(_: Vec<RefOr<Schema>>) -> RefOr<Schema> {
            let items = ArrayBuilder::new().items(Ref::from_schema_name(T::name()));
            OneOfBuilder::new()
                .description(Some(
                    "A list that comes from one read: its items, or why it was not read.",
                ))
                .item(
                    ObjectBuilder::new()
                        .property("items", items)
                        .required("items"),
                )
                .item(error())
                .into()
        }
    }

    impl<T: ToSchema> ToSchema for Listed<T> {
        fn name() -> Cow<'static, str> {
            Cow::Borrowed("Listed")
        }

        fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
            either::<T>(schemas);
        }
    }

    impl<T: ToSchema> ComposeSchema for Loaded<T> {
        fn compose(_: Vec<RefOr<Schema>>) -> RefOr<Schema> {
            OneOfBuilder::new()
                .description(Some(
                    "An object that comes from one read: its fields, or why it was not read.",
                ))
                .item(Ref::from_schema_name(T::name()))
                .item(error())
                .into()
        }
    }

    impl<T: ToSchema> ToSchema for Loaded<T> {
        fn name() -> Cow<'static, str> {
            Cow::Borrowed("Loaded")
        }

        fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
            either::<T>(schemas);
        }
    }

    /// `{ "error": Status }`.
    fn error() -> ObjectBuilder {
        ObjectBuilder::new()
            .property("error", Ref::from_schema_name(Status::name()))
            .required("error")
    }

    /// The schemas of `T` and [`Status`], which the composed one names.
    fn either<T: ToSchema>(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((T::name().into_owned(), T::schema()));
        T::schemas(schemas);
        schemas.push((Status::name().into_owned(), Status::schema()));
        Status::schemas(schemas);
    }
}

impl<T> Listed<T> {
    /// The items; `None` when the list was not read.
    #[must_use]
    pub fn items(&self) -> Option<&[T]> {
        match self {
            Self::Items(items) => Some(items),
            Self::Error(_) => None,
        }
    }

    /// Why it was not read.
    #[must_use]
    pub const fn error(&self) -> Option<&Status> {
        match self {
            Self::Items(_) => None,
            Self::Error(error) => Some(error),
        }
    }
}

impl<T> From<Result<Vec<T>, Status>> for Listed<T> {
    fn from(read: Result<Vec<T>, Status>) -> Self {
        match read {
            Ok(items) => Self::Items(items),
            Err(error) => Self::Error(error),
        }
    }
}

/// What a [`Status`] names: the object, the fields, and how long to wait.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct StatusDetails {
    /// The object's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The API group.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The kind, or, on a refusal or an absent API, the resource (`deployments`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// The fields that failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<StatusCause>,
    /// How long to wait before trying again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<u32>,
}

/// One field that failed: a `meta/v1` `StatusCause`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct StatusCause {
    /// The cause (`FieldValueInvalid`, `FieldValueRequired`, …).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// What is wrong with the field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// The field's path (`spec.replicas`, `spec.template.spec.containers[0].image`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub field: String,
}

/// `CauseTypeFieldValueInvalid`: the field is set to a value that does not read.
pub const FIELD_VALUE_INVALID: &str = "FieldValueInvalid";
/// `CauseTypeFieldValueRequired`: the field is needed and not set.
pub const FIELD_VALUE_REQUIRED: &str = "FieldValueRequired";

impl Status {
    /// A status with `code`, `reason` and `message`, and no details.
    #[must_use]
    pub fn new(code: u16, reason: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
            message: message.into(),
            details: None,
            denied: None,
        }
    }

    /// A status for an answer with only `code` and `message`, with the reason
    /// `NewGenericServerResponse` gives that code [apimachinery-errors].
    ///
    /// [apimachinery-errors]: https://github.com/kubernetes/apimachinery/blob/master/pkg/api/errors/errors.go
    #[must_use]
    pub fn from_code(code: u16, message: impl Into<String>) -> Self {
        let reason = match code {
            400 => "BadRequest",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "NotFound",
            405 => "MethodNotAllowed",
            406 => "NotAcceptable",
            409 => "Conflict",
            415 => "UnsupportedMediaType",
            422 => "Invalid",
            429 => "TooManyRequests",
            503 => "ServiceUnavailable",
            504 => "Timeout",
            500.. => "InternalError",
            _ => "",
        };
        Self::new(code, reason, message)
    }

    /// The person may not do `verb` on `resource`, as `NewForbidden` writes it: `403
    /// Forbidden`, with the resource in `details.kind`.
    #[must_use]
    pub fn forbidden(group: &str, resource: &str, message: impl Into<String>) -> Self {
        Self::new(403, "Forbidden", message).with_details(StatusDetails {
            group: group.to_owned(),
            kind: resource.to_owned(),
            ..StatusDetails::default()
        })
    }

    /// The API of `resource` is not served, as `NewNotFound` writes it: `404 NotFound`, with the
    /// resource in `details.kind`.
    #[must_use]
    pub fn not_found(group: &str, resource: &str) -> Self {
        let qualified = qualified(resource, group);
        Self::new(404, "NotFound", format!("{qualified} is not served")).with_details(
            StatusDetails {
                group: group.to_owned(),
                kind: resource.to_owned(),
                ..StatusDetails::default()
            },
        )
    }

    /// The object `name` of `kind` has fields that do not read, as `NewInvalid` writes it: `422
    /// Invalid`, with the kind in `details.kind` and one cause per field.
    #[must_use]
    pub fn invalid(group: &str, kind: &str, name: &str, causes: Vec<StatusCause>) -> Self {
        let qualified = qualified(kind, group);
        let fields = causes
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let message = if fields.is_empty() {
            format!("{qualified} {name:?} is invalid")
        } else {
            format!("{qualified} {name:?} is invalid: {fields}")
        };
        Self::new(422, "Invalid", message).with_details(StatusDetails {
            name: name.to_owned(),
            group: group.to_owned(),
            kind: kind.to_owned(),
            causes,
            retry_after_seconds: None,
        })
    }

    /// The field `field` of the object `name` of `kind` in `api_version` is set to a value that
    /// does not read, because of `error`: [`Status::invalid`] with one
    /// [`StatusCause::invalid`]. An object that does not read at all is the field `""`.
    #[must_use]
    pub fn invalid_field(
        api_version: &str,
        kind: &str,
        name: &str,
        field: &str,
        error: &impl ToString,
    ) -> Self {
        Self::invalid(
            group_of(api_version),
            kind,
            name,
            vec![StatusCause::invalid(field, error)],
        )
    }

    /// The field `field` of the object `name` of `kind` in `api_version` is needed and not set:
    /// [`Status::invalid`] with one [`StatusCause::required`].
    #[must_use]
    pub fn required_field(api_version: &str, kind: &str, name: &str, field: &str) -> Self {
        Self::invalid(
            group_of(api_version),
            kind,
            name,
            vec![StatusCause::required(field)],
        )
    }

    /// The same status, with `details`.
    #[must_use]
    pub fn with_details(self, details: StatusDetails) -> Self {
        Self {
            details: Some(Box::new(details)),
            ..self
        }
    }

    /// Whether kube-apiserver refused the person: `401 Unauthorized` or `403 Forbidden`, which
    /// kube's own `Status::is_forbidden` tells apart from the rest [k8s-codes].
    ///
    /// [k8s-codes]: https://kubernetes.io/docs/reference/using-api/api-concepts/#http-status-codes
    #[must_use]
    pub const fn is_refusal(&self) -> bool {
        matches!(self.code, 401 | 403)
    }

    /// Whether the object, or the API, does not exist: `404 Not Found`, as kube's
    /// `Status::is_not_found`.
    #[must_use]
    pub const fn is_not_found(&self) -> bool {
        self.code == 404
    }

    /// How long kube-apiserver asked clients to wait (`details.retryAfterSeconds`).
    #[must_use]
    pub fn retry_after_seconds(&self) -> Option<u32> {
        self.details.as_ref()?.retry_after_seconds
    }

    /// Whether it names the object or a field it found invalid (`details.name`,
    /// `details.causes`). A JSON Patch that does not apply (a failed `test`, a `remove` of a path
    /// that is gone) is refused with `422` and empty details; a patch whose result is invalid
    /// names the field (observed on k3s v1.36.5).
    #[must_use]
    pub fn names_invalid_field(&self) -> bool {
        self.details
            .as_ref()
            .is_some_and(|d| !d.name.is_empty() || !d.causes.is_empty())
    }

    /// The resource or kind it names, as `kind.group` (`deployments.apps`, `secrets`); empty
    /// when it names none.
    #[must_use]
    pub fn resource(&self) -> String {
        self.details
            .as_ref()
            .map_or_else(String::new, |d| qualified(&d.kind, &d.group))
    }

    /// The fields it names.
    #[must_use]
    pub fn causes(&self) -> &[StatusCause] {
        self.details.as_ref().map_or(&[], |d| d.causes.as_slice())
    }

    /// The object it names does not read at all: a cause names no field.
    #[must_use]
    pub fn names_whole_object(&self) -> bool {
        self.causes().iter().any(|c| c.field.is_empty())
    }
}

impl StatusCause {
    /// A field set to a value that does not read, because of `error`.
    #[must_use]
    pub fn invalid(field: &str, error: &impl ToString) -> Self {
        Self {
            reason: FIELD_VALUE_INVALID.to_owned(),
            message: error.to_string(),
            field: field.to_owned(),
        }
    }

    /// A field that is needed and not set.
    #[must_use]
    pub fn required(field: &str) -> Self {
        Self {
            reason: FIELD_VALUE_REQUIRED.to_owned(),
            message: "Required value".to_owned(),
            field: field.to_owned(),
        }
    }
}

impl std::fmt::Display for StatusCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.field.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.field, self.message)
        }
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The group of `api_version` (`postgresql.cnpg.io/v1`), `""` for the core group (`v1`).
#[must_use]
pub fn group_of(api_version: &str) -> &str {
    api_version.rsplit_once('/').map_or("", |(group, _)| group)
}

/// `kind.group`, or `kind` in the core group.
fn qualified(kind: &str, group: &str) -> String {
    if group.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind}.{group}")
    }
}

/// Whether the person may do something: the `status` of a `SubjectAccessReview`
/// (`authorization.k8s.io/v1` `SubjectAccessReviewStatus`).
///
/// A review that could not be made is neither allowed nor denied, with the error in
/// `evaluationError`: only trying tells.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct AccessReview {
    /// The action is allowed.
    pub allowed: bool,
    /// The action is denied. Neither `allowed` nor `denied` means no rule decides it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub denied: bool,
    /// Why, as the authorizer wrote it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Why the review could not be made.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub evaluation_error: String,
}

impl AccessReview {
    /// Allowed.
    #[must_use]
    pub fn allowed() -> Self {
        Self {
            allowed: true,
            ..Self::default()
        }
    }

    /// Denied.
    #[must_use]
    pub fn denied() -> Self {
        Self {
            denied: true,
            ..Self::default()
        }
    }

    /// A review that could not be made, because of `error`.
    #[must_use]
    pub fn failed(error: &impl ToString) -> Self {
        Self {
            evaluation_error: error.to_string(),
            ..Self::default()
        }
    }

    /// Allowed when both are; denied when either is denied; otherwise not known.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        if self.denied || (!other.denied && !self.allowed) {
            self
        } else {
            other
        }
    }

    /// Whether the review answered no.
    #[must_use]
    pub const fn is_denied(&self) -> bool {
        !self.allowed && self.denied
    }

    /// Whether the review could not be made, so only trying tells.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        !self.allowed && !self.denied
    }
}

impl<E: std::fmt::Display> From<Result<bool, E>> for AccessReview {
    fn from(answer: Result<bool, E>) -> Self {
        match answer {
            Ok(true) => Self::allowed(),
            Ok(false) => Self::denied(),
            Err(error) => Self::failed(&error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_read_names_the_resource_in_details_kind() {
        let json = serde_json::to_value(Status::forbidden("apps", "deployments", "no")).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"code": 403, "reason": "Forbidden", "message": "no",
                               "details": {"group": "apps", "kind": "deployments"}})
        );
    }

    #[test]
    fn an_absent_api_is_not_found() {
        let status = Status::not_found("k8up.io", "schedules");
        assert!(status.is_not_found());
        assert_eq!(status.reason, "NotFound");
        assert_eq!(status.details.as_ref().unwrap().kind, "schedules");
    }

    #[test]
    fn an_object_with_a_bad_field_is_invalid_with_one_cause_per_field() {
        let status = Status::invalid(
            "postgresql.cnpg.io",
            "Cluster",
            "pg",
            vec![
                StatusCause::invalid("spec.instances", &"invalid type: string"),
                StatusCause::required("spec.storage.size"),
            ],
        );
        assert_eq!(status.code, 422);
        assert_eq!(status.reason, "Invalid");
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["details"]["kind"], "Cluster");
        assert_eq!(json["details"]["name"], "pg");
        assert_eq!(json["details"]["causes"][0]["reason"], "FieldValueInvalid");
        assert_eq!(json["details"]["causes"][0]["field"], "spec.instances");
        assert_eq!(json["details"]["causes"][1]["reason"], "FieldValueRequired");
        assert_eq!(
            status.message,
            "Cluster.postgresql.cnpg.io \"pg\" is invalid: spec.instances: invalid type: \
             string, spec.storage.size: Required value"
        );
    }

    #[test]
    fn a_review_that_failed_is_neither_allowed_nor_denied() {
        let review = AccessReview::from(Err::<bool, _>("timeout"));
        assert!(review.is_unknown());
        assert_eq!(
            serde_json::to_value(&review).unwrap(),
            serde_json::json!({"allowed": false, "evaluationError": "timeout"})
        );
    }

    #[test]
    fn two_reviews_are_denied_when_either_is() {
        let denied = AccessReview::denied();
        assert!(AccessReview::allowed().and(denied.clone()).is_denied());
        assert!(AccessReview::failed(&"x").and(denied).is_denied());
        assert!(
            AccessReview::allowed()
                .and(AccessReview::failed(&"x"))
                .is_unknown()
        );
        assert!(AccessReview::allowed().and(AccessReview::allowed()).allowed);
    }
}
