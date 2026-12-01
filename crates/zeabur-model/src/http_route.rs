//! What Zeabur asks of a Gateway API `HTTPRoute` that the `gateway-api` crate's types do not say.
//!
//! Routes are read through the standard-channel types of the `gateway-api` crate. This module adds
//! the questions Zeabur asks of them: where a route sends, which Gateways it asks to attach to and
//! which of them accepted it. Defaults follow the Gateway API reference [gateway-spec].
//!
//! [gateway-spec]: https://gateway-api.sigs.k8s.io/reference/api-spec/1.4/spec/

use gateway_api::httproutes::{
    HttpRoute, HttpRouteParentRefs, HttpRouteRulesBackendRefs, HttpRouteStatusParents,
    HttpRouteStatusParentsParentRef,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;

/// The Gateway API group.
pub const GATEWAY_GROUP: &str = "gateway.networking.k8s.io";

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
    pub name: &'a str,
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
            name: &parent.name,
            section_name: parent.section_name.as_deref(),
            port: parent.port,
        }
    }
}

impl<'a> From<&'a HttpRouteStatusParentsParentRef> for ParentKey<'a> {
    fn from(parent: &'a HttpRouteStatusParentsParentRef) -> Self {
        Self {
            group: parent.group.as_deref(),
            kind: parent.kind.as_deref(),
            namespace: parent.namespace.as_deref(),
            name: &parent.name,
            section_name: parent.section_name.as_deref(),
            port: parent.port,
        }
    }
}

impl<'a> ParentKey<'a> {
    /// The namespace and name of the Gateway this names, `route_namespace` standing in for an
    /// absent namespace; `None` when the parent is another kind, such as a mesh's Service.
    #[must_use]
    pub fn gateway(self, route_namespace: &'a str) -> Option<(&'a str, &'a str)> {
        let group = self.group.unwrap_or(GATEWAY_GROUP);
        let kind = self.kind.unwrap_or("Gateway");
        (group == GATEWAY_GROUP && kind == "Gateway")
            .then(|| (self.namespace.unwrap_or(route_namespace), self.name))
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
pub fn accepted(status: &HttpRouteStatusParents) -> Option<&Condition> {
    status.conditions.iter().find(|c| c.type_ == "Accepted")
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
            .map(|(path, backend)| (path, backend.name.as_str()))
    }

    fn named_local_services(&self) -> impl Iterator<Item = &str> {
        local_backends(self).map(|(_, backend)| backend.name.as_str())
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
            .flat_map(|status| &status.parents)
            .filter(move |status| {
                self.gateway_parents().any(|parent| {
                    ParentKey::from(parent).names(ParentKey::from(&status.parent_ref), namespace)
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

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
            name: name.to_owned(),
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
            name: "edge",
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
                (
                    s.parent_ref.name.as_str(),
                    s.parent_ref.section_name.as_deref(),
                )
            })
            .collect();
        assert_eq!(current, [("edge", Some("https")), ("whole", None)]);
        assert_eq!(
            route
                .gateway_parents()
                .map(|p| p.name.as_str())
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
        let mut route = route(&json!([{"name": "web"}]));
        route.spec.rules.get_or_insert_default().push(
            serde_json::from_value(json!({"backendRefs": [
                {"name": "other", "kind": "ServiceImport"},
                {"name": "api"},
            ]}))
            .expect("a rule"),
        );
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
