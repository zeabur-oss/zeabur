//! Rules that no request field carries, named in the API's description so a client checks a form
//! as the server does.

use std::borrow::Cow;

use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, Schema, SchemaType, Type};
use utoipa::{PartialSchema, ToSchema};
use zeabur_model::kernel::dns::{DNS_LABEL_PATTERN, LABEL_MAX, RFC1035_LABEL_PATTERN};
use zeabur_model::kernel::names::{DATABASE_NAME_MAX, TOOLS_LABEL};

/// A project's name, which is its namespace's: a DNS label. Names starting with `kube-` are
/// Kubernetes' own, and a plan that creates one is refused.
#[derive(Debug)]
pub struct ProjectName;

impl PartialSchema for ProjectName {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .description(Some("A project's namespace: a DNS label."))
            .max_length(Some(LABEL_MAX))
            .pattern(Some(DNS_LABEL_PATTERN))
            .into()
    }
}

impl ToSchema for ProjectName {
    fn name() -> Cow<'static, str> {
        Cow::Borrowed("ProjectName")
    }
}

/// A database's name, which every object made for it carries in its `zeabur.com/database` label;
/// a plan that creates an object with another is refused.
#[derive(Debug)]
pub struct DatabaseName;

impl PartialSchema for DatabaseName {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .description(Some(
                "A database's name, as the label zeabur.com/database of its objects carries it.",
            ))
            .max_length(Some(DATABASE_NAME_MAX))
            .pattern(Some(RFC1035_LABEL_PATTERN))
            .into()
    }
}

impl ToSchema for DatabaseName {
    fn name() -> Cow<'static, str> {
        Cow::Borrowed("DatabaseName")
    }
}

/// The `kubectl drain` flag that leaves Zeabur's terminal pods out, so the drain does not evict
/// the terminal it runs in.
#[derive(Debug)]
pub struct DrainPodSelector;

impl PartialSchema for DrainPodSelector {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .description(Some(
                "The drain flag that leaves Zeabur's terminal pods out.",
            ))
            .default(Some(serde_json::Value::String(format!(
                "--pod-selector='!{TOOLS_LABEL}'"
            ))))
            .into()
    }
}

impl ToSchema for DrainPodSelector {
    fn name() -> Cow<'static, str> {
        Cow::Borrowed("DrainPodSelector")
    }
}

/// An sslip.io or nip.io name, which resolves to the address it carries and needs no DNS record.
#[derive(Debug)]
pub struct SslipName;

impl PartialSchema for SslipName {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .description(Some(
                "An sslip.io or nip.io name, which needs no DNS record.",
            ))
            .pattern(Some(r"\.(sslip|nip)\.io$"))
            .into()
    }
}

impl ToSchema for SslipName {
    fn name() -> Cow<'static, str> {
        Cow::Borrowed("SslipName")
    }
}
