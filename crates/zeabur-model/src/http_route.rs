//! A Gateway API `HTTPRoute` as Zeabur reads it, and what Zeabur asks of it.
//!
//! The cluster owns the schema of a route, and its Gateway controller may serve a newer one than
//! the standard channel Zeabur was built against, with filters and fields of the experimental
//! channel. A route is therefore read through the fields Zeabur uses: an unknown field is ignored,
//! and a filter type or a match type Zeabur does not know reads as `Unknown`, so it leaves the
//! route readable. The spec and the status each read whole: a part that does not read is a gap, and
//! the rest still reads. A plan that changes a route writes on [`HttpRoute::raw`], the object as
//! listed, so a field Zeabur does not read survives. A test checks the fields against the CRD of
//! the Gateway API release the catalogue installs (`fixtures/crds/traefik.yaml`).
//!
//! The questions Zeabur asks of a route are where it sends, which Gateways it asks to attach to
//! and which of them accepted it. Defaults follow the Gateway API reference [gateway-spec].
//!
//! [gateway-spec]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
#[expect(clippy::disallowed_types, reason = "the route object as on the wire")]
use serde_json::Value;

use crate::status::Status;

/// The Gateway API group.
pub const GATEWAY_GROUP: &str = "gateway.networking.k8s.io";

/// The `apiVersion` the view reads.
const GATEWAY_API_VERSION: &str = "gateway.networking.k8s.io/v1";

/// An `HTTPRoute`, read through the fields Zeabur uses (`gateway.networking.k8s.io/v1`, Gateway API
/// 1.4 [gateway-spec]).
///
/// The other fields are a read-only view of [`HttpRoute::raw`]: change the object on the raw
/// `Value`.
///
/// [gateway-spec]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::disallowed_types,
    reason = "`raw` is the route as the cluster serves it, with fields of newer channels"
)]
pub struct HttpRoute {
    /// `metadata`.
    pub metadata: ObjectMeta,
    /// `spec`; empty when the object has none.
    pub spec: HttpRouteSpec,
    /// `status`.
    pub status: Option<HttpRouteStatus>,
    /// The fields that are set and do not read, each with why. The view leaves them out, so a
    /// conclusion drawn from this route may miss them: a plan that could change what the route
    /// does stops.
    pub errors: Vec<Status>,
    /// The object as listed, with every field it has. A plan writes on it.
    ///
    /// Edge: the route as the cluster serves it, which may hold fields of a newer or experimental
    /// channel; a write keeps them unchanged.
    pub raw: Value,
}

impl HttpRoute {
    /// The route `object` is. A spec or a status that does not read (a `hostnames` that is a
    /// string) is left out and named in [`HttpRoute::errors`]; the other part still reads.
    ///
    /// Edge: `object` is the route as listed, kept as [`HttpRoute::raw`]; its name is read before
    /// its `metadata` reads, so an error can name it.
    ///
    /// # Errors
    ///
    /// When `object` is not a map, or its `metadata` does not read: the route cannot be named.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "`object` is the route as listed, kept as `HttpRoute::raw`"
    )]
    pub fn from_value(object: Value) -> Result<Self, ReadError> {
        let name = object
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let Some(fields) = object.as_object() else {
            return Err(ReadError {
                name,
                message: "the object is not a map".to_owned(),
            });
        };
        let metadata = part::<ObjectMeta>(fields.get("metadata"))
            .map_err(|message| ReadError {
                name: name.clone(),
                message,
            })?
            .unwrap_or_default();
        let mut errors = Vec::new();
        let spec: Option<HttpRouteSpec> = read(fields, &name, "spec", &mut errors);
        let status: Option<HttpRouteStatus> = read(fields, &name, "status", &mut errors);
        Ok(Self {
            metadata,
            spec: spec.unwrap_or_default(),
            status,
            errors,
            raw: object,
        })
    }

    /// Whether every field Zeabur reads of the route read.
    #[must_use]
    pub const fn reads(&self) -> bool {
        self.errors.is_empty()
    }

    /// Whether every forwarding backend is a local Service accepted by name.
    pub fn routes_only_to(&self, mut accepts: impl FnMut(&str) -> bool) -> bool {
        self.spec
            .rules
            .iter()
            .flatten()
            .flat_map(|rule| rule.backend_refs.iter().flatten())
            .filter(|backend| forwards(backend))
            .all(|backend| {
                is_local_service(backend, self.metadata.namespace.as_deref())
                    && backend.name.as_deref().is_some_and(&mut accepts)
            })
    }

    /// Whether the spec read: where the route sends and which hostnames it answers to. A plan that
    /// could change either needs it; the status only says what a controller made of the spec.
    #[must_use]
    pub fn spec_reads(&self) -> bool {
        self.errors
            .iter()
            .all(|e| e.causes().iter().all(|c| c.field.starts_with("status")))
    }
}

/// `value` as a `T`; `None` when it is absent or null.
///
/// Edge: one top-level field of the listed route, read alone so that the others still read.
#[expect(
    clippy::disallowed_types,
    reason = "one top-level field of the listed route, read alone so that the others still read"
)]
fn part<T: serde::de::DeserializeOwned>(value: Option<&Value>) -> Result<Option<T>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => T::deserialize(value).map(Some).map_err(|e| e.to_string()),
    }
}

/// The field `field` of `fields` as a `T`, and an error in `errors` when it does not read.
///
/// Edge: `fields` are the top-level fields of the listed route, each read alone.
#[expect(
    clippy::disallowed_types,
    reason = "`fields` are the top-level fields of the listed route, each read alone"
)]
fn read<T: serde::de::DeserializeOwned>(
    fields: &serde_json::Map<String, Value>,
    name: &str,
    field: &str,
    errors: &mut Vec<Status>,
) -> Option<T> {
    part(fields.get(field)).unwrap_or_else(|message| {
        errors.push(Status::invalid_field(
            GATEWAY_API_VERSION,
            "HTTPRoute",
            name,
            field,
            &message,
        ));
        None
    })
}

impl<'de> Deserialize<'de> for HttpRoute {
    /// Edge: reads the route as listed, kept whole as [`HttpRoute::raw`].
    #[expect(
        clippy::disallowed_types,
        reason = "reads the route as listed, kept whole as `HttpRoute::raw`"
    )]
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_value(Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl Serialize for HttpRoute {
    /// The object as listed.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.raw.serialize(serializer)
    }
}

/// Why an `HTTPRoute` cannot be read at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    /// The route's name, when it has one.
    pub name: String,
    /// What is wrong with it.
    pub message: String,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTPRoute {} does not read: {}", self.name, self.message)
    }
}

impl std::error::Error for ReadError {}

/// `spec` of an `HTTPRoute` (`HTTPRouteSpec`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteSpec {
    /// `hostnames`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostnames: Option<Vec<String>>,
    /// `parentRefs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_refs: Option<Vec<HttpRouteParentRefs>>,
    /// `rules`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<HttpRouteRules>>,
}

/// A `ParentReference`, in `spec.parentRefs` and in the `parentRef` of a status entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteParentRefs {
    /// `group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// `kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `namespace`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// `port`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i32>,
    /// `sectionName`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_name: Option<String>,
}

/// A `ParentReference` of a status entry: the same as in the spec.
pub type HttpRouteStatusParentsParentRef = HttpRouteParentRefs;

/// An entry of `spec.rules` (`HTTPRouteRule`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRules {
    /// `backendRefs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_refs: Option<Vec<HttpRouteRulesBackendRefs>>,
    /// `filters`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<HttpRouteRulesFilters>>,
    /// `matches`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<Vec<HttpRouteRulesMatches>>,
}

/// An entry of `backendRefs` (`HTTPBackendRef`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesBackendRefs {
    /// `group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// `kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `namespace`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// `port`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i32>,
    /// `weight`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<i32>,
}

/// An entry of a rule's `filters` (`HTTPRouteFilter`), of the standard or the experimental
/// channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesFilters {
    /// `type`, such as `RequestRedirect`.
    pub r#type: FilterType,
    /// `requestRedirect`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_redirect: Option<HttpRouteRulesFiltersRequestRedirect>,
}

/// The type of a filter. A newer channel adds types, which read as `Unknown`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the Gateway API names them")]
pub enum FilterType {
    RequestHeaderModifier,
    ResponseHeaderModifier,
    RequestMirror,
    RequestRedirect,
    #[serde(rename = "URLRewrite")]
    UrlRewrite,
    ExtensionRef,
    #[serde(rename = "CORS")]
    Cors,
    /// A type of a newer channel, such as `ExternalAuth`.
    #[default]
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// `requestRedirect` of a filter (`HTTPRequestRedirectFilter`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesFiltersRequestRedirect {
    /// `scheme`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    /// `hostname`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// `statusCode`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<i64>,
}

/// An entry of a rule's `matches` (`HTTPRouteMatch`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesMatches {
    /// `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<HttpRouteRulesMatchesPath>,
    /// `headers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<HttpRouteRulesMatchesNamed>>,
    /// `queryParams`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_params: Option<Vec<HttpRouteRulesMatchesNamed>>,
    /// `method`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

impl HttpRouteRulesMatches {
    /// The path, `/` when the match names none; `None` when it is a pattern.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        let Some(path) = &self.path else {
            return Some("/");
        };
        match path.r#type {
            None | Some(PathMatchType::Exact | PathMatchType::PathPrefix) => {
                Some(path.value.as_deref().unwrap_or("/"))
            }
            Some(PathMatchType::RegularExpression | PathMatchType::Unknown) => None,
        }
    }

    /// Whether each request for the path matches, whatever its method, headers and query.
    #[must_use]
    pub fn takes_every_request(&self) -> bool {
        self.headers.iter().flatten().next().is_none()
            && self.query_params.iter().flatten().next().is_none()
            && self.method.is_none()
    }
}

/// A header or a query parameter that a match asks for (`HTTPHeaderMatch`,
/// `HTTPQueryParamMatch`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesMatchesNamed {
    /// `name`.
    pub name: String,
}

/// `path` of a match (`HTTPPathMatch`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesMatchesPath {
    /// `type`; absent is `PathPrefix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<PathMatchType>,
    /// `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// How a path matches. A newer channel may add a type, which reads as `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the Gateway API names them")]
pub enum PathMatchType {
    Exact,
    PathPrefix,
    RegularExpression,
    /// A type of a newer channel.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A condition's status; Kubernetes fixes the three values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[expect(missing_docs, reason = "the values say it")]
pub enum ConditionStatus {
    True,
    False,
    #[default]
    Unknown,
}

impl HttpRouteCondition {
    /// Whether the condition is `condition_type` and says `status`.
    #[must_use]
    pub fn is(&self, condition_type: &str, status: ConditionStatus) -> bool {
        self.r#type == condition_type && self.status == status
    }

    /// Whether the condition is of one of `types` and says `False`.
    #[must_use]
    pub fn refuses(&self, types: &[&str]) -> bool {
        self.status == ConditionStatus::False && types.contains(&self.r#type.as_str())
    }
}

/// `status` of an `HTTPRoute`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteStatus {
    /// `parents`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parents: Option<Vec<HttpRouteStatusParents>>,
}

/// An entry of `status.parents` (`RouteParentStatus`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteStatusParents {
    /// `parentRef`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_ref: Option<HttpRouteParentRefs>,
    /// `conditions`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Vec<HttpRouteCondition>>,
}

/// A condition of a status entry (`metav1.Condition`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteCondition {
    /// `type`.
    pub r#type: String,
    /// `status`.
    pub status: ConditionStatus,
    /// `reason`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `message`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `observedGeneration`: the `metadata.generation` that the condition is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// `lastTransitionTime`, as RFC 3339 text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_transition_time: Option<String>,
}

/// A parent a route asks to attach to, in the spec or in a status entry (Gateway API
/// `ParentReference`, <https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#parentreference>).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParentKey<'a> {
    /// The API group; absent is `gateway.networking.k8s.io`, empty is the core group.
    pub group: Option<&'a str>,
    /// The kind; absent is `Gateway`.
    pub kind: Option<&'a str>,
    /// The object's namespace; absent is the route's own.
    pub namespace: Option<&'a str>,
    /// The object's name.
    pub name: Option<&'a str>,
    /// A listener of the Gateway; absent is the whole object.
    pub section_name: Option<&'a str>,
    /// The port the route targets.
    pub port: Option<i32>,
}

impl<'a> From<&'a HttpRouteParentRefs> for ParentKey<'a> {
    fn from(parent: &'a HttpRouteParentRefs) -> Self {
        Self {
            group: parent.group.as_deref(),
            kind: parent.kind.as_deref(),
            namespace: parent.namespace.as_deref(),
            name: parent.name.as_deref(),
            section_name: parent.section_name.as_deref(),
            port: parent.port,
        }
    }
}

impl<'a> ParentKey<'a> {
    /// The namespace and name of the Gateway this names, `route_namespace` standing in for an
    /// absent namespace; `None` when the parent is another kind, such as a mesh's Service, or
    /// names nothing.
    #[must_use]
    pub fn gateway(self, route_namespace: &'a str) -> Option<(&'a str, &'a str)> {
        let group = self.group.unwrap_or(GATEWAY_GROUP);
        let kind = self.kind.unwrap_or("Gateway");
        if group == GATEWAY_GROUP && kind == "Gateway" {
            Some((self.namespace.unwrap_or(route_namespace), self.name?))
        } else {
            None
        }
    }

    /// Whether `other`, a status entry's `parentRef`, is this parent of the spec: the same group,
    /// kind, namespace and name once the defaults are filled in, and exactly the same `sectionName`
    /// and `port`, set or not. A status entry's `parentRef` "corresponds with a `ParentRef` in the
    /// spec" [gateway-routeparentstatus], and an unset `sectionName` "will reference the entire
    /// resource" [gateway-parentreference], not any section.
    ///
    /// [gateway-routeparentstatus]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#routeparentstatus
    /// [gateway-parentreference]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#parentreference
    #[must_use]
    pub fn names(self, other: Self, route_namespace: &str) -> bool {
        let same = |a: Option<&str>, b: Option<&str>, default: &str| {
            a.unwrap_or(default) == b.unwrap_or(default)
        };
        same(self.group, other.group, GATEWAY_GROUP)
            && same(self.kind, other.kind, "Gateway")
            && same(self.namespace, other.namespace, route_namespace)
            && self.name == other.name
            && same(self.section_name, other.section_name, "")
            && self.port == other.port
    }
}

/// Whether requests are forwarded to `backend`.
///
/// "If weight is set to 0, no traffic should be forwarded for this entry. If unspecified, weight
/// defaults to 1" (<https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#httpbackendref>).
#[must_use]
pub fn forwards(backend: &HttpRouteRulesBackendRefs) -> bool {
    backend.weight != Some(0)
}

/// Whether `backend` is a Service of `namespace`, the route's own.
#[must_use]
pub fn is_local_service(backend: &HttpRouteRulesBackendRefs, namespace: Option<&str>) -> bool {
    backend.kind.as_deref().is_none_or(|kind| kind == "Service")
        && backend.group.as_deref().is_none_or(str::is_empty)
        && backend
            .namespace
            .as_deref()
            .is_none_or(|n| Some(n) == namespace)
}

/// The parent's conditions about the route as it is now.
///
/// A condition whose `observedGeneration` is not `metadata.generation` "is out of date with respect
/// to the current state of the instance" [k8s-condition] and is left out. One without it is kept.
///
/// [k8s-condition]: https://github.com/kubernetes/apimachinery/blob/v0.34.0/pkg/apis/meta/v1/types.go
fn current<'a>(
    route: &HttpRoute,
    status: &'a HttpRouteStatusParents,
) -> impl Iterator<Item = &'a HttpRouteCondition> {
    let generation = route.metadata.generation;
    status.conditions.iter().flatten().filter(move |c| {
        c.observed_generation.is_none()
            || generation.is_none()
            || c.observed_generation == generation
    })
}

/// The parent's `Accepted` condition, when its controller set one for the route as it is now.
#[must_use]
pub fn accepted<'a>(
    route: &HttpRoute,
    status: &'a HttpRouteStatusParents,
) -> Option<&'a HttpRouteCondition> {
    current(route, status).find(|c| c.r#type == "Accepted")
}

/// The condition with which the parent refuses the route or one of its backends.
fn refused_by<'a>(
    route: &HttpRoute,
    status: &'a HttpRouteStatusParents,
) -> Option<&'a HttpRouteCondition> {
    current(route, status).find(|c| c.refuses(&["Accepted", "ResolvedRefs"]))
}

/// What Zeabur asks of an `HTTPRoute`.
pub trait HttpRouteExt {
    /// The route's name; empty when it has none (kube-apiserver never returns such an object).
    fn route_name(&self) -> &str;

    /// The names of the Kubernetes Services the route sends to in its own namespace: backends of
    /// kind `Service` (the default) in the core group (the default), whose namespace is absent or
    /// the route's own, and whose weight is not 0 ([`forwards`]). A backend in another namespace
    /// is another Service, however it is named
    /// (<https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#backendref>).
    fn local_services(&self) -> impl Iterator<Item = &str>;

    /// [`Self::local_services`], each with the port of its backend.
    fn local_service_ports(&self) -> impl Iterator<Item = (&str, Option<i32>)>;

    /// [`Self::local_services`], each with the field path naming its backend
    /// (`spec.rules[0].backendRefs[1]`).
    fn local_service_refs(&self) -> impl Iterator<Item = (String, &str)>;

    /// The names of every Service of the route's namespace it names as a backend, weight 0
    /// included: one edit to the weight away from receiving its requests.
    fn named_local_services(&self) -> impl Iterator<Item = &str>;

    /// The Gateways among `spec.parentRefs` ([`ParentKey::gateway`]); a mesh's Service parent is
    /// left out.
    fn gateway_parents(&self) -> impl Iterator<Item = &HttpRouteParentRefs>;

    /// The entries of `status.parents` about a Gateway the spec names now (see
    /// [`ParentKey::names`]). An entry for a parent removed from `spec.parentRefs` is left out:
    /// its controller "should ensure that entries to status populated with their `ControllerName`
    /// are cleaned up when they are no longer necessary", but until it does, the entry says
    /// nothing about where the route attaches
    /// (<https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/#routeparentstatus>).
    fn gateway_parent_statuses(&self) -> impl Iterator<Item = &HttpRouteStatusParents>;

    /// Whether a Gateway accepts the route as it is now, with all its backends.
    fn is_served(&self) -> bool;

    /// Why no Gateway serves the route: the first condition that refuses it. `None` when a Gateway
    /// serves it or has not decided on the route as it is now.
    fn refusal(&self) -> Option<&HttpRouteCondition>;

    /// Whether the route sends to a Service of its own namespace that `is_one` accepts by name.
    fn routes_to(&self, is_one: impl FnMut(&str) -> bool) -> bool {
        self.local_services().any(is_one)
    }
}

/// Whether this backend sends requests to the project's maintenance port.
#[must_use]
pub fn maintenance_backend(
    backend: &HttpRouteRulesBackendRefs,
    namespace: Option<&str>,
    server: Option<&crate::adapters::error_pages::PageServer>,
) -> bool {
    server.is_some_and(|s| {
        is_local_service(backend, namespace)
            && forwards(backend)
            && backend.name.as_deref() == Some(s.name.as_str())
            && backend.port == Some(s.maintenance)
    })
}

/// The backends that are Services of `namespace`, with their field paths.
fn local_backends(route: &HttpRoute) -> impl Iterator<Item = (String, &HttpRouteRulesBackendRefs)> {
    let namespace = route.metadata.namespace.as_deref();
    route
        .spec
        .rules
        .iter()
        .flatten()
        .enumerate()
        .flat_map(|(rule, value)| {
            value
                .backend_refs
                .iter()
                .flatten()
                .enumerate()
                .map(move |(index, backend)| (rule, index, backend))
        })
        .filter(move |(_, _, backend)| is_local_service(backend, namespace))
        .map(|(rule, index, backend)| (format!("spec.rules[{rule}].backendRefs[{index}]"), backend))
}

impl HttpRouteExt for HttpRoute {
    fn route_name(&self) -> &str {
        self.metadata.name.as_deref().unwrap_or_default()
    }

    fn local_services(&self) -> impl Iterator<Item = &str> {
        self.local_service_refs().map(|(_, name)| name)
    }

    fn local_service_ports(&self) -> impl Iterator<Item = (&str, Option<i32>)> {
        local_backends(self)
            .filter(|(_, backend)| forwards(backend))
            .filter_map(|(_, backend)| Some((backend.name.as_deref()?, backend.port)))
    }

    fn local_service_refs(&self) -> impl Iterator<Item = (String, &str)> {
        local_backends(self)
            .filter(|(_, backend)| forwards(backend))
            .filter_map(|(path, backend)| Some((path, backend.name.as_deref()?)))
    }

    fn named_local_services(&self) -> impl Iterator<Item = &str> {
        local_backends(self).filter_map(|(_, backend)| backend.name.as_deref())
    }

    fn gateway_parents(&self) -> impl Iterator<Item = &HttpRouteParentRefs> {
        let namespace = self.metadata.namespace.as_deref().unwrap_or_default();
        self.spec
            .parent_refs
            .iter()
            .flatten()
            .filter(move |parent| ParentKey::from(*parent).gateway(namespace).is_some())
    }

    fn is_served(&self) -> bool {
        self.gateway_parent_statuses().any(|status| {
            accepted(self, status).is_some_and(|c| c.status == ConditionStatus::True)
                && refused_by(self, status).is_none()
        })
    }

    fn refusal(&self) -> Option<&HttpRouteCondition> {
        let refusals: Option<Vec<_>> = self
            .gateway_parent_statuses()
            .map(|status| refused_by(self, status))
            .collect();
        refusals?.first().copied()
    }

    fn gateway_parent_statuses(&self) -> impl Iterator<Item = &HttpRouteStatusParents> {
        let namespace = self.metadata.namespace.as_deref().unwrap_or_default();
        self.status
            .iter()
            .flat_map(|status| status.parents.iter().flatten())
            .filter(move |status| {
                status.parent_ref.as_ref().is_some_and(|status_ref| {
                    self.gateway_parents().any(|parent| {
                        ParentKey::from(parent).names(ParentKey::from(status_ref), namespace)
                    })
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::status::FIELD_VALUE_INVALID;

    /// The `HTTPRoute` of the Gateway API 1.4 guides on HTTP routing and redirects, with the status
    /// a controller writes.
    #[test]
    fn a_route_of_the_gateway_api_guides_reads() {
        let object = json!({
            "apiVersion": "gateway.networking.k8s.io/v1",
            "kind": "HTTPRoute",
            "metadata": {"name": "http-app-1", "namespace": "default"},
            "spec": {
                "parentRefs": [{"name": "example-gateway", "sectionName": "http"}],
                "hostnames": ["foo.example.com"],
                "rules": [
                    {
                        "matches": [{
                            "path": {"type": "PathPrefix", "value": "/bar"},
                            "headers": [{"name": "env", "value": "canary"}],
                        }],
                        "backendRefs": [
                            {"name": "foo-v1", "port": 8080, "weight": 90},
                            {"name": "foo-v2", "port": 8080, "weight": 10},
                        ],
                    },
                    {"filters": [{
                        "type": "RequestRedirect",
                        "requestRedirect": {"scheme": "https", "hostname": "bar.example.com", "statusCode": 301},
                    }]},
                ],
            },
            "status": {"parents": [{
                "parentRef": {"name": "example-gateway", "sectionName": "http"},
                "controllerName": "example.net/gateway-controller",
                "conditions": [{
                    "type": "Accepted", "status": "True", "reason": "Accepted",
                    "message": "", "observedGeneration": 1,
                    "lastTransitionTime": "2026-01-01T00:00:00Z",
                }],
            }]},
        });
        let route = HttpRoute::from_value(object.clone()).expect("a route");
        let rules = route.spec.rules.as_deref().expect("rules");
        assert_eq!(
            route.spec.hostnames.as_deref(),
            Some(&["foo.example.com".to_owned()][..])
        );
        assert_eq!(
            route.local_services().collect::<Vec<_>>(),
            ["foo-v1", "foo-v2"]
        );
        let path = rules[0]
            .matches
            .as_deref()
            .and_then(<[_]>::first)
            .and_then(|m| m.path.as_ref());
        assert_eq!(path.and_then(|p| p.r#type), Some(PathMatchType::PathPrefix));
        let redirect = rules[1].filters.as_deref().and_then(<[_]>::first);
        assert_eq!(
            redirect.map(|f| f.r#type),
            Some(FilterType::RequestRedirect)
        );
        let status = route.gateway_parent_statuses().next().expect("a status");
        assert!(accepted(&route, status).is_some_and(|c| c.is("Accepted", ConditionStatus::True)));
        assert!(route.reads());
        assert_eq!(route.raw, object);
    }

    /// A filter, a match type and a field of a newer channel, which Zeabur's HTTPRoute types do not
    /// name.
    #[test]
    fn extra_fields_and_a_new_enum_value_still_read() {
        let object = json!({
            "apiVersion": "gateway.networking.k8s.io/v1",
            "kind": "HTTPRoute",
            "metadata": {"name": "web", "namespace": "shop", "annotations": {"a": "b"}},
            "spec": {
                "hostnames": ["web.example.test"],
                "useDefaultGateways": "All",
                "rules": [{
                    "name": "main",
                    "sessionPersistence": {"type": "Cookie"},
                    "matches": [{"path": {"type": "Wildcard", "value": "/*"}}],
                    "filters": [{
                        "type": "ExternalAuth",
                        "externalAuth": {"protocol": "HTTP", "backendRef": {"name": "auth"}},
                    }],
                    "backendRefs": [{"name": "web", "port": 80, "futureField": true}],
                }],
            },
            "status": {"parents": [{
                "parentRef": {"name": "edge"},
                "controllerName": "example.net/c",
                "conditions": [{"type": "AConditionALaterReleaseAdds", "status": "Unknown"}],
            }]},
        });
        let route = HttpRoute::from_value(object.clone()).expect("a route");
        let rule = &route.spec.rules.as_deref().expect("rules")[0];
        let filter = &rule.filters.as_deref().expect("filters")[0];
        assert_eq!(filter.r#type, FilterType::Unknown);
        let path = rule
            .matches
            .as_deref()
            .and_then(<[_]>::first)
            .and_then(|m| m.path.as_ref());
        assert_eq!(path.and_then(|p| p.r#type), Some(PathMatchType::Unknown));
        assert_eq!(route.local_services().collect::<Vec<_>>(), ["web"]);
        assert!(route.reads());
        // Every field survives for a write.
        assert_eq!(route.raw, object);
        assert_eq!(serde_json::to_value(&route).expect("json"), object);
    }

    #[test]
    fn a_spec_that_does_not_read_is_named_and_the_status_still_reads() {
        let route = HttpRoute::from_value(json!({
            "metadata": {"name": "broken"},
            "spec": {
                "hostnames": "web.example.test",
                "parentRefs": [{"name": "edge"}],
            },
            "status": {"parents": [{"parentRef": {"name": "edge"}, "conditions": []}]},
        }))
        .expect("a route");
        assert!(!route.reads());
        assert!(!route.spec_reads());
        let causes: Vec<_> = route.errors.iter().flat_map(Status::causes).collect();
        assert_eq!(causes.len(), 1, "{causes:?}");
        assert_eq!(causes[0].field, "spec");
        assert_eq!(causes[0].reason, FIELD_VALUE_INVALID);
        assert_eq!(route.errors[0].reason, "Invalid");
        assert_eq!(route.spec, HttpRouteSpec::default());
        assert!(route.status.is_some());
        assert_eq!(route.metadata.name.as_deref(), Some("broken"));
    }

    #[test]
    fn a_status_that_does_not_read_leaves_the_spec() {
        let route = HttpRoute::from_value(json!({
            "metadata": {"name": "odd"},
            "spec": {"hostnames": ["web.example.test"]},
            "status": {"parents": {"edge": true}},
        }))
        .expect("a route");
        assert!(!route.reads());
        assert!(route.spec_reads());
        assert_eq!(route.status, None);
        assert_eq!(
            route.spec.hostnames.as_deref(),
            Some(&["web.example.test".to_owned()][..])
        );
    }

    #[test]
    fn a_route_without_a_status_reads() {
        let route = HttpRoute::from_value(json!({
            "metadata": {"name": "new"},
            "spec": {"hostnames": ["web.example.test"]},
        }))
        .expect("a route");
        assert!(route.reads());
        assert_eq!(route.status, None);
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let object: Value = serde_saphyr::from_str(include_str!(
            "../fixtures/upstream/gateway-api-v1.6.3/bar-httproute.yaml"
        ))
        .expect("yaml");
        let route = HttpRoute::from_value(object).expect("a route");
        assert!(route.reads());
        assert_eq!(
            route.local_services().collect::<Vec<_>>(),
            ["bar-svc-canary", "bar-svc"]
        );
        assert_eq!(
            route
                .gateway_parents()
                .filter_map(|p| p.name.as_deref())
                .collect::<Vec<_>>(),
            ["example-gateway"]
        );
    }

    #[test]
    fn a_route_whose_metadata_does_not_read_cannot_be_named() {
        let error =
            HttpRoute::from_value(json!({"metadata": {"name": 3}})).expect_err("a name is text");
        assert!(error.to_string().contains("does not read"), "{error}");
    }

    fn route(backends: &Value) -> HttpRoute {
        serde_json::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1",
            "kind": "HTTPRoute",
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"rules": [{"backendRefs": backends}]},
        }))
        .expect("a route")
    }

    fn parent(name: &str, namespace: Option<&str>, section: Option<&str>) -> HttpRouteParentRefs {
        HttpRouteParentRefs {
            name: Some(name.to_owned()),
            namespace: namespace.map(str::to_owned),
            section_name: section.map(str::to_owned),
            ..HttpRouteParentRefs::default()
        }
    }

    #[test]
    fn a_parent_is_a_gateway_of_the_routes_namespace_unless_it_says_otherwise() {
        let key = |group: Option<&'static str>,
                   kind: Option<&'static str>,
                   namespace: Option<&'static str>| ParentKey {
            group,
            kind,
            namespace,
            name: Some("edge"),
            section_name: None,
            port: None,
        };
        assert_eq!(
            key(None, None, None).gateway("shop"),
            Some(("shop", "edge"))
        );
        assert_eq!(
            key(Some(GATEWAY_GROUP), Some("Gateway"), Some("infra")).gateway("shop"),
            Some(("infra", "edge"))
        );
        // The core group's Service is a mesh parent, not a Gateway.
        assert_eq!(key(Some(""), Some("Service"), None).gateway("shop"), None);
        assert_eq!(key(None, Some("ListenerSet"), None).gateway("shop"), None);
    }

    #[test]
    fn a_zero_weight_backend_is_named_but_sent_nothing() {
        let route = route(&json!([
            {"name": "live"},
            {"name": "parked", "weight": 0},
        ]));
        assert_eq!(route.local_services().collect::<Vec<_>>(), ["live"]);
        assert_eq!(
            route.named_local_services().collect::<Vec<_>>(),
            ["live", "parked"]
        );
        assert!(!route.routes_to(|name| name == "parked"));
    }

    #[test]
    fn only_status_entries_for_a_current_gateway_parent_count() {
        let mesh = json!({"group": "", "kind": "Service", "name": "web"});
        let entry = |parent_ref: Value| json!({"parentRef": parent_ref, "controllerName": "example.test/c", "conditions": []});
        let route: HttpRoute = serde_json::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1",
            "kind": "HTTPRoute",
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"parentRefs": [
                {"name": "edge", "sectionName": "https"},
                {"name": "whole"},
                mesh,
            ]},
            "status": {"parents": [
                // The same parent with its defaults written out.
                entry(json!({
                    "group": GATEWAY_GROUP, "kind": "Gateway", "name": "edge",
                    "namespace": "shop", "sectionName": "https",
                })),
                entry(json!({"name": "edge", "sectionName": "http"})),
                entry(json!({"name": "old"})),
                entry(json!({"name": "whole", "namespace": "other"})),
                // Left from when the spec named one listener: not the entry for the whole Gateway.
                entry(json!({"name": "whole", "sectionName": "https"})),
                entry(json!({"name": "whole"})),
                // A mesh's Service parent is no Gateway.
                entry(mesh),
            ]},
        }))
        .expect("a route");
        let current: Vec<(&str, Option<&str>)> = route
            .gateway_parent_statuses()
            .map(|s| {
                let parent = s.parent_ref.as_ref().expect("a parent");
                (
                    parent.name.as_deref().expect("a name"),
                    parent.section_name.as_deref(),
                )
            })
            .collect();
        assert_eq!(current, [("edge", Some("https")), ("whole", None)]);
        assert_eq!(
            route
                .gateway_parents()
                .filter_map(|p| p.name.as_deref())
                .collect::<Vec<_>>(),
            ["edge", "whole"]
        );
        assert!(
            ParentKey::from(&parent("a", None, None))
                .gateway("shop")
                .is_some()
        );
    }

    #[test]
    fn a_condition_about_an_earlier_generation_neither_serves_nor_refuses() {
        let entry = |gateway: &str, accepted: (&str, Value), resolved: (&str, Value)| {
            let condition = |kind: &str, (status, observed): (&str, Value)| json!({"type": kind, "status": status, "observedGeneration": observed});
            json!({"parentRef": {"name": gateway}, "conditions": [
                condition("Accepted", accepted), condition("ResolvedRefs", resolved)]})
        };
        let yes = |observed: Value| ("True", observed);
        let no = |observed: Value| ("False", observed);
        let (old, now) = (json!(1), json!(2));
        for (case, parents, served, refused) in [
            (
                "accepted now",
                vec![entry("a", yes(now.clone()), yes(now.clone()))],
                true,
                None,
            ),
            (
                "accepted before",
                vec![entry("a", yes(old.clone()), yes(old.clone()))],
                false,
                None,
            ),
            (
                "refused now",
                vec![entry("a", no(now.clone()), yes(now.clone()))],
                false,
                Some("Accepted"),
            ),
            (
                "refused before",
                vec![entry("a", no(old.clone()), no(old.clone()))],
                false,
                None,
            ),
            (
                "no generation",
                vec![entry("a", no(Value::Null), yes(Value::Null))],
                false,
                Some("Accepted"),
            ),
            (
                "backend refused now",
                vec![entry("a", yes(now.clone()), no(now.clone()))],
                false,
                Some("ResolvedRefs"),
            ),
            (
                "one refuses, one has not decided",
                vec![
                    entry("a", no(now.clone()), yes(now.clone())),
                    entry("b", yes(old.clone()), yes(old)),
                ],
                false,
                None,
            ),
            (
                "one refuses, one serves",
                vec![
                    entry("a", no(now.clone()), yes(now.clone())),
                    entry("b", yes(now.clone()), yes(now)),
                ],
                true,
                None,
            ),
        ] {
            let route: HttpRoute = serde_json::from_value(json!({
                "metadata": {"name": "web", "namespace": "shop", "generation": 2},
                "spec": {"parentRefs": [{"name": "a"}, {"name": "b"}]},
                "status": {"parents": parents},
            }))
            .expect("a route");
            assert_eq!(route.is_served(), served, "{case}");
            assert_eq!(
                route.refusal().map(|c| c.r#type.as_str()),
                refused,
                "{case}"
            );
        }
    }

    #[test]
    fn backends_carry_their_field_path() {
        let route: HttpRoute = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"rules": [
                {"backendRefs": [{"name": "web"}]},
                {"backendRefs": [
                    {"name": "other", "kind": "ServiceImport"},
                    {"name": "api"},
                ]},
            ]},
        }))
        .expect("a route");
        assert_eq!(
            route.local_service_refs().collect::<Vec<_>>(),
            [
                ("spec.rules[0].backendRefs[0]".to_owned(), "web"),
                ("spec.rules[1].backendRefs[1]".to_owned(), "api"),
            ]
        );
    }

    #[test]
    fn only_core_services_of_the_routes_namespace_count() {
        let route = route(&json!([
            {"name": "plain"},
            {"name": "same-namespace", "namespace": "shop", "group": "", "kind": "Service"},
            {"name": "other-namespace", "namespace": "billing"},
            {"name": "other-group", "group": "example.com", "kind": "Service"},
            {"name": "other-kind", "kind": "ServiceImport"},
        ]));
        assert_eq!(
            route.local_services().collect::<Vec<_>>(),
            ["plain", "same-namespace"]
        );
        assert!(!route.routes_only_to(|_| true));
        assert!(route.routes_to(|name| name == "plain"));
        assert!(!route.routes_to(|name| name == "other-namespace"));
    }
}
