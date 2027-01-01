//! Objects Zeabur writes whole that k8s-openapi has no type for.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Serialize;
use zeabur_model::GATEWAY_GROUP;

/// A Gateway API `HTTPRoute`. [`zeabur_model::http_route::HttpRoute`] is one as the cluster serves
/// it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewHttpRoute<S> {
    api_version: String,
    kind: &'static str,
    metadata: ObjectMeta,
    spec: S,
}

impl<S> NewHttpRoute<S> {
    pub(crate) fn new(metadata: ObjectMeta, spec: S) -> Self {
        Self {
            api_version: format!("{GATEWAY_GROUP}/v1"),
            kind: "HTTPRoute",
            metadata,
            spec,
        }
    }
}

/// A Traefik `Middleware`, with only the fields Zeabur writes.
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
