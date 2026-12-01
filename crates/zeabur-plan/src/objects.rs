//! Traefik's `Middleware`, which Zeabur writes whole.
//!
//! k8s-openapi has no type for it, so it declares only the fields Zeabur writes.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Serialize;

/// A Traefik `Middleware`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Middleware {
    pub api_version: String,
    pub kind: &'static str,
    pub metadata: ObjectMeta,
    pub spec: MiddlewareSpec,
}

/// The one section of a `Middleware` spec that Zeabur writes.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum MiddlewareSpec {
    RedirectRegex {
        regex: String,
        replacement: String,
        permanent: bool,
    },
    BasicAuth {
        secret: String,
        remove_header: bool,
    },
    IpAllowList {
        source_range: Vec<String>,
    },
    Errors {
        status: Vec<String>,
        service: ErrorsService,
        query: String,
    },
}

/// The Service an `errors` middleware asks for the page.
#[derive(Debug, Serialize)]
pub(crate) struct ErrorsService {
    pub name: String,
    pub port: i32,
}
