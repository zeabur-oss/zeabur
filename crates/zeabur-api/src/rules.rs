//! Rules that no request field carries, named in the API's description so a client checks a form
//! as the server does.

use std::borrow::Cow;

use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, Schema, SchemaType, Type};
use utoipa::{PartialSchema, ToSchema};
use zeabur_model::kernel::dns::{DNS_LABEL_PATTERN, LABEL_MAX, RFC1035_LABEL_PATTERN};
use zeabur_model::kernel::names::{DATABASE_NAME_MAX, TOOLS_LABEL};
use zeabur_plan::{GIT_HOST_PATTERN, GIT_SCHEME_PATTERN, GIT_SEGMENT_PATTERN};

use crate::projects::deploy_keys::KNOWN_HOSTS;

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

fn text(description: &str, pattern: &str) -> RefOr<Schema> {
    ObjectBuilder::new()
        .schema_type(SchemaType::Type(Type::String))
        .description(Some(description))
        .pattern(Some(pattern))
        .into()
}

macro_rules! pattern_schema {
    ($(#[$doc:meta])* $name:ident, $description:expr, $pattern:expr) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name;

        impl PartialSchema for $name {
            fn schema() -> RefOr<Schema> {
                text($description, &$pattern)
            }
        }

        impl ToSchema for $name {
            fn name() -> Cow<'static, str> {
                Cow::Borrowed(stringify!($name))
            }
        }
    };
}

pattern_schema!(
    /// The host of a Git repository URL.
    GitRepositoryHost,
    "The host of a Git repository URL, in lower case, with its port when it names one.",
    GIT_HOST_PATTERN
);

pattern_schema!(
    /// One segment of a Git repository's path.
    GitRepositoryPathSegment,
    "One segment of a Git repository's path.",
    GIT_SEGMENT_PATTERN
);

pattern_schema!(
    /// The scheme of a Git repository URL.
    GitUrlScheme,
    "The scheme of a Git repository URL.",
    GIT_SCHEME_PATTERN
);

pattern_schema!(
    /// A Git host whose SSH host keys Zeabur pins.
    PinnedGitHost,
    "A Git host whose SSH host keys Zeabur pins; any other host takes the person's known_hosts.",
    pinned_pattern()
);

fn pinned_pattern() -> String {
    let hosts: Vec<String> = KNOWN_HOSTS
        .iter()
        .map(|(host, _)| host.replace('.', r"\."))
        .collect();
    format!("^({})$", hosts.join("|"))
}
