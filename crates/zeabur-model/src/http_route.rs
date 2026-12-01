//! A Gateway API `HTTPRoute` as Zeabur reads it, and what Zeabur asks of it.
//!
//! The cluster owns the schema of a route, and its Gateway controller may serve a newer one than
//! the standard channel Zeabur was built against, with filters and fields of the experimental
//! channel. A route is therefore read through a view of the fields Zeabur uses: every field is
//! optional, an unknown field is ignored and an enum is a `String`, so a filter or a match type
//! that Zeabur does not know leaves the route readable. A plan that changes a route writes on
//! [`HttpRoute::raw`], the object as listed, so a field Zeabur does not read survives.
//!
//! The questions Zeabur asks of a route are where it sends, which Gateways it asks to attach to
//! and which of them accepted it. Defaults follow the Gateway API reference [gateway-spec].
//!
//! [gateway-spec]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::{Field, ViewGap};

/// The Gateway API group.
pub const GATEWAY_GROUP: &str = "gateway.networking.k8s.io";

/// The release of the Gateway API the view follows.
const GATEWAY_API: &str = "Gateway API v1.4";

/// An `HTTPRoute`, read through the fields Zeabur uses (`gateway.networking.k8s.io/v1`, Gateway API
/// 1.4 [gateway-spec]).
///
/// The other fields are a read-only view of [`HttpRoute::raw`]: change the object on the raw
/// `Value`.
///
/// [gateway-spec]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/
#[derive(Debug, Clone, PartialEq)]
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
    pub unread: Vec<ViewGap>,
    /// The object as listed, with every field it has. A plan writes on it.
    pub raw: Value,
}

/// The fields of an `HTTPRoute` that [`HttpRoute`] reads; one that is set and does not read is
/// kept as such.
#[derive(Deserialize)]
struct HttpRouteFields {
    #[serde(default)]
    metadata: Field<ObjectMeta>,
    #[serde(default)]
    spec: Field<SpecFields>,
    #[serde(default)]
    status: Field<StatusFields>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpecFields {
    #[serde(default)]
    hostnames: Field<Vec<String>>,
    #[serde(default)]
    parent_refs: Field<Vec<HttpRouteParentRefs>>,
    #[serde(default)]
    rules: Field<Vec<HttpRouteRules>>,
}

#[derive(Default, Deserialize)]
struct StatusFields {
    #[serde(default)]
    parents: Field<Vec<HttpRouteStatusParents>>,
}

impl HttpRoute {
    /// The route `object` is. A field that is set and does not read (a `hostnames` that is a
    /// string) is left out of the view and named in [`HttpRoute::unread`]; the rest reads.
    ///
    /// # Errors
    ///
    /// When `object` is not a map, or its `metadata` does not read: the route cannot be named.
    pub fn from_value(object: Value) -> Result<Self, ReadError> {
        let name = object
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let fields: HttpRouteFields =
            serde_json::from_value(object.clone()).map_err(|e| ReadError {
                name: name.clone(),
                message: e.to_string(),
            })?;
        let mut unread = Vec::new();
        let metadata = match fields.metadata {
            Field::Unread(message) => return Err(ReadError { name, message }),
            Field::Read(metadata) => metadata,
            Field::Absent => ObjectMeta::default(),
        };
        let spec = fields
            .spec
            .read("spec", GATEWAY_API, &mut unread)
            .unwrap_or_default();
        let status = fields.status.read("status", GATEWAY_API, &mut unread);
        Ok(Self {
            metadata,
            spec: HttpRouteSpec {
                hostnames: spec
                    .hostnames
                    .read("spec.hostnames", GATEWAY_API, &mut unread),
                parent_refs: spec
                    .parent_refs
                    .read("spec.parentRefs", GATEWAY_API, &mut unread),
                rules: spec.rules.read("spec.rules", GATEWAY_API, &mut unread),
            },
            status: status.map(|status| HttpRouteStatus {
                parents: status
                    .parents
                    .read("status.parents", GATEWAY_API, &mut unread),
            }),
            unread,
            raw: object,
        })
    }

    /// A copy with `metadata` in place of its own and no status: the spec as listed, with the
    /// fields Zeabur does not read.
    #[must_use]
    pub fn with_metadata(&self, metadata: ObjectMeta) -> Self {
        let raw = serde_json::json!({
            "apiVersion": format!("{GATEWAY_GROUP}/v1"),
            "kind": "HTTPRoute",
            "metadata": serde_json::to_value(&metadata).unwrap_or_default(),
            "spec": self.raw.get("spec").cloned().unwrap_or_default(),
        });
        Self {
            metadata,
            spec: self.spec.clone(),
            status: None,
            unread: self
                .unread
                .iter()
                .filter(|u| u.path.starts_with("spec"))
                .cloned()
                .collect(),
            raw,
        }
    }

    /// Whether every field Zeabur reads of the route read.
    #[must_use]
    pub const fn reads(&self) -> bool {
        self.unread.is_empty()
    }

    /// Whether the spec read: where the route sends and which hostnames it answers to. A plan that
    /// could change either needs it; the status only says what a controller made of the spec.
    #[must_use]
    pub fn spec_reads(&self) -> bool {
        self.unread.iter().all(|u| u.path.starts_with("status"))
    }
}

impl<'de> Deserialize<'de> for HttpRoute {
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteSpec {
    /// `hostnames`.
    pub hostnames: Option<Vec<String>>,
    /// `parentRefs`.
    pub parent_refs: Option<Vec<HttpRouteParentRefs>>,
    /// `rules`.
    pub rules: Option<Vec<HttpRouteRules>>,
}

/// A `ParentReference`, in `spec.parentRefs` and in the `parentRef` of a status entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteParentRefs {
    /// `group`.
    pub group: Option<String>,
    /// `kind`.
    pub kind: Option<String>,
    /// `name`.
    pub name: Option<String>,
    /// `namespace`.
    pub namespace: Option<String>,
    /// `port`.
    pub port: Option<i32>,
    /// `sectionName`.
    pub section_name: Option<String>,
}

/// A `ParentReference` of a status entry: the same as in the spec.
pub type HttpRouteStatusParentsParentRef = HttpRouteParentRefs;

/// An entry of `spec.rules` (`HTTPRouteRule`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRules {
    /// `backendRefs`.
    pub backend_refs: Option<Vec<HttpRouteRulesBackendRefs>>,
    /// `filters`.
    pub filters: Option<Vec<HttpRouteRulesFilters>>,
    /// `matches`.
    pub matches: Option<Vec<HttpRouteRulesMatches>>,
}

/// An entry of `backendRefs` (`HTTPBackendRef`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesBackendRefs {
    /// `group`.
    pub group: Option<String>,
    /// `kind`.
    pub kind: Option<String>,
    /// `name`.
    pub name: Option<String>,
    /// `namespace`.
    pub namespace: Option<String>,
    /// `port`.
    pub port: Option<i32>,
    /// `weight`.
    pub weight: Option<i32>,
}

/// An entry of a rule's `filters` (`HTTPRouteFilter`), of the standard or the experimental
/// channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesFilters {
    /// `type`, such as `RequestRedirect`; a value Zeabur does not know is kept.
    pub r#type: Option<String>,
    /// `requestRedirect`.
    pub request_redirect: Option<HttpRouteRulesFiltersRequestRedirect>,
}

/// `requestRedirect` of a filter (`HTTPRequestRedirectFilter`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesFiltersRequestRedirect {
    /// `hostname`.
    pub hostname: Option<String>,
    /// `statusCode`.
    pub status_code: Option<i64>,
}

/// An entry of a rule's `matches` (`HTTPRouteMatch`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesMatches {
    /// `path`.
    pub path: Option<HttpRouteRulesMatchesPath>,
}

/// `path` of a match (`HTTPPathMatch`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteRulesMatchesPath {
    /// `type`: `Exact`, `PathPrefix` or `RegularExpression`; a value Zeabur does not know is kept.
    pub r#type: Option<String>,
    /// `value`.
    pub value: Option<String>,
}

impl HttpRouteCondition {
    /// Whether the condition is `condition_type` and says `status` (`True`, `False`).
    #[must_use]
    pub fn is(&self, condition_type: &str, status: &str) -> bool {
        self.r#type.as_deref() == Some(condition_type) && self.status.as_deref() == Some(status)
    }

    /// Whether the condition is of one of `types` and says `False`.
    #[must_use]
    pub fn refuses(&self, types: &[&str]) -> bool {
        self.status.as_deref() == Some("False")
            && self.r#type.as_deref().is_some_and(|t| types.contains(&t))
    }
}

/// `status` of an `HTTPRoute`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteStatus {
    /// `parents`.
    pub parents: Option<Vec<HttpRouteStatusParents>>,
}

/// An entry of `status.parents` (`RouteParentStatus`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteStatusParents {
    /// `parentRef`.
    pub parent_ref: Option<HttpRouteParentRefs>,
    /// `conditions`.
    pub conditions: Option<Vec<HttpRouteCondition>>,
}

/// A condition of a status entry (`metav1.Condition`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRouteCondition {
    /// `type`.
    pub r#type: Option<String>,
    /// `status`: `True`, `False` or `Unknown`.
    pub status: Option<String>,
    /// `reason`.
    pub reason: Option<String>,
    /// `message`.
    pub message: Option<String>,
    /// `lastTransitionTime`, as RFC 3339 text.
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

/// The parent's `Accepted` condition, when its controller set one.
#[must_use]
pub fn accepted(status: &HttpRouteStatusParents) -> Option<&HttpRouteCondition> {
    status
        .conditions
        .iter()
        .flatten()
        .find(|c| c.r#type.as_deref() == Some("Accepted"))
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

    /// Whether the route sends to a Service of its own namespace that `is_one` accepts by name.
    fn routes_to(&self, is_one: impl FnMut(&str) -> bool) -> bool {
        self.local_services().any(is_one)
    }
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
        .filter(move |(_, _, backend)| {
            backend.kind.as_deref().is_none_or(|kind| kind == "Service")
                && backend.group.as_deref().is_none_or(str::is_empty)
                && backend
                    .namespace
                    .as_deref()
                    .is_none_or(|n| Some(n) == namespace)
        })
        .map(|(rule, index, backend)| (format!("spec.rules[{rule}].backendRefs[{index}]"), backend))
}

impl HttpRouteExt for HttpRoute {
    fn route_name(&self) -> &str {
        self.metadata.name.as_deref().unwrap_or_default()
    }

    fn local_services(&self) -> impl Iterator<Item = &str> {
        self.local_service_refs().map(|(_, name)| name)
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
        assert_eq!(path.and_then(|p| p.r#type.as_deref()), Some("PathPrefix"));
        let redirect = rules[1].filters.as_deref().and_then(<[_]>::first);
        assert_eq!(
            redirect.and_then(|f| f.r#type.as_deref()),
            Some("RequestRedirect")
        );
        let status = route.gateway_parent_statuses().next().expect("a status");
        assert!(accepted(status).is_some_and(|c| c.is("Accepted", "True")));
        assert!(route.reads());
        assert_eq!(route.raw, object);
    }

    /// A filter, a match type and a field of a newer channel, which the standard channel of the
    /// `gateway-api` crate does not know.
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
                "conditions": [{"type": "Accepted", "status": "Maybe"}],
            }]},
        });
        let route = HttpRoute::from_value(object.clone()).expect("a route");
        let rule = &route.spec.rules.as_deref().expect("rules")[0];
        let filter = &rule.filters.as_deref().expect("filters")[0];
        assert_eq!(filter.r#type.as_deref(), Some("ExternalAuth"));
        let path = rule
            .matches
            .as_deref()
            .and_then(<[_]>::first)
            .and_then(|m| m.path.as_ref());
        assert_eq!(path.and_then(|p| p.r#type.as_deref()), Some("Wildcard"));
        assert_eq!(route.local_services().collect::<Vec<_>>(), ["web"]);
        // Every field survives for a write.
        assert_eq!(route.raw, object);
        assert_eq!(serde_json::to_value(&route).expect("json"), object);
    }

    #[test]
    fn a_field_of_the_wrong_type_is_named_and_the_rest_still_reads() {
        let route = HttpRoute::from_value(json!({
            "metadata": {"name": "broken"},
            "spec": {
                "hostnames": "web.example.test",
                "parentRefs": [{"name": "edge"}],
                "rules": [{"backendRefs": [{"name": "web", "port": "http"}]}],
            },
        }))
        .expect("a route");
        assert!(!route.reads());
        let paths: Vec<_> = route.unread.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(paths, ["spec.hostnames", "spec.rules"]);
        assert!(
            matches!(route.unread[0].reason, crate::ViewGapReason::Unread { .. }),
            "{:?}",
            route.unread
        );
        assert_eq!(route.spec.parent_refs.as_deref().map(<[_]>::len), Some(1));
        assert_eq!(route.metadata.name.as_deref(), Some("broken"));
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
        assert!(route.routes_to(|name| name == "plain"));
        assert!(!route.routes_to(|name| name == "other-namespace"));
    }
}
