//! What a plan reads of a route, by kind: its hostnames and the Services it sends to. The writes
//! are in [`crate::route_writes`].

use std::collections::BTreeSet;

use k8s_openapi::api::networking::v1::Ingress;
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;
use zeabur_model::http_route::HttpRoute;

use crate::change::{Plan, RouteKind, Target};
use crate::checks::ResourceRef;
use crate::json::ReadError;
use crate::plan::{ErrorKind, PlanError, error, http_route_target, ingress_target};

impl RouteKind {
    /// The kind as Kubernetes names it.
    pub(crate) const fn kind_name(self) -> &'static str {
        match self {
            Self::Ingress => "Ingress",
            Self::HttpRoute => "HTTPRoute",
        }
    }

    /// The object named `name`, as a plan addresses it.
    pub(crate) fn target(self, name: &str) -> Target {
        match self {
            Self::Ingress => ingress_target(name),
            Self::HttpRoute => http_route_target(name),
        }
    }

    pub(crate) fn resource(self) -> ResourceRef {
        let (group, resource) = match self {
            Self::Ingress => ("networking.k8s.io", "ingresses"),
            Self::HttpRoute => ("gateway.networking.k8s.io", "httproutes"),
        };
        ResourceRef {
            group: group.to_owned(),
            version: "v1".to_owned(),
            resource: resource.to_owned(),
        }
    }

    /// The hostnames of `object`, in order.
    ///
    /// # Errors
    ///
    /// When an `HTTPRoute` does not read ([`read_http_route`]).
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn hosts(self, object: &Value) -> Result<Vec<String>, PlanError> {
        match self {
            Self::Ingress => Ok(ingress_hosts(object)?),
            Self::HttpRoute => Ok(read_http_route(object)?.spec.hostnames.unwrap_or_default()),
        }
    }

    /// The names of the Services `object` sends to.
    ///
    /// # Errors
    ///
    /// When an `HTTPRoute` does not read ([`read_http_route`]).
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn services(self, object: &Value) -> Result<BTreeSet<String>, PlanError> {
        match self {
            Self::Ingress => Ok(ingress_services(object)?),
            Self::HttpRoute => Ok(read_http_route(object)?
                .spec
                .rules
                .into_iter()
                .flatten()
                .flat_map(|r| r.backend_refs.into_iter().flatten())
                .filter_map(|b| b.name)
                .filter(|name| !name.is_empty())
                .collect()),
        }
    }

    /// Whether `hostname` is all that `object` routes, so removing it deletes the route. Without
    /// its last rule, an Ingress with no default backend is invalid; without hostnames, an
    /// `HTTPRoute` answers every host.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn is_last_host(self, object: &Value, hostname: &str) -> Result<bool, PlanError> {
        match self {
            Self::Ingress => {
                let spec = read_ingress(object)?.spec.unwrap_or_default();
                let rules = spec.rules.unwrap_or_default();
                Ok(!rules.is_empty()
                    && rules.iter().all(|r| r.host.as_deref() == Some(hostname))
                    && spec.default_backend.is_none())
            }
            Self::HttpRoute => Ok(self.hosts(object)? == [hostname]),
        }
    }
}

impl Plan {
    /// The name of the `BuildRun` it creates.
    #[must_use]
    pub fn build_run(&self) -> Option<&str> {
        self.objects
            .iter()
            .find(|o| o.target.kind == "BuildRun" && o.before.is_none())
            .map(|o| o.target.name.as_str())
    }

    /// The hostnames that no route of the project has any more after the plan. `ingresses` and
    /// `http_routes` are the project's, as they are before it.
    ///
    /// # Errors
    ///
    /// When a route the plan writes does not read.
    pub fn unrouted_hosts(
        &self,
        ingresses: &[Ingress],
        http_routes: &[HttpRoute],
    ) -> Result<BTreeSet<String>, PlanError> {
        let mut gone = BTreeSet::new();
        let mut kept = BTreeSet::new();
        let mut written = BTreeSet::new();
        for object in &self.objects {
            let Some(kind) = [RouteKind::Ingress, RouteKind::HttpRoute]
                .into_iter()
                .find(|kind| kind.target(&object.target.name) == object.target)
            else {
                continue;
            };
            written.insert((kind.kind_name(), object.target.name.as_str()));
            for (side, hosts) in [(&object.before, &mut gone), (&object.after, &mut kept)] {
                if let Some(route) = side {
                    hosts.extend(kind.hosts(route)?);
                }
            }
        }
        let stays = |kind: RouteKind, name: Option<&String>| {
            name.is_some_and(|name| !written.contains(&(kind.kind_name(), name.as_str())))
        };
        let by_ingresses = ingresses
            .iter()
            .filter(|i| stays(RouteKind::Ingress, i.metadata.name.as_ref()))
            .flat_map(|i| i.spec.iter().flat_map(|s| s.rules.iter().flatten()))
            .filter_map(|rule| rule.host.as_deref());
        let by_http_routes = http_routes
            .iter()
            .filter(|r| stays(RouteKind::HttpRoute, r.metadata.name.as_ref()))
            .flat_map(|r| r.spec.hostnames.iter().flatten().map(String::as_str));
        for host in by_ingresses.chain(by_http_routes) {
            gone.remove(host);
        }
        Ok(gone.difference(&kept).cloned().collect())
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn read_ingress(object: &Value) -> Result<Ingress, ReadError> {
    crate::json::read(object)
}

/// The hostnames of Ingress `object`, in order.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn ingress_hosts(object: &Value) -> Result<Vec<String>, ReadError> {
    Ok(read_ingress(object)?
        .spec
        .into_iter()
        .flat_map(|s| s.rules.into_iter().flatten())
        .filter_map(|r| r.host)
        .collect())
}

/// The names of the Services Ingress `object` sends to.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn ingress_services(object: &Value) -> Result<BTreeSet<String>, ReadError> {
    Ok(read_ingress(object)?
        .spec
        .into_iter()
        .flat_map(|s| s.rules.into_iter().flatten())
        .flat_map(|r| r.http.into_iter().flat_map(|h| h.paths))
        .filter_map(|p| p.backend.service.map(|s| s.name))
        .collect())
}

/// `object` as an `HTTPRoute`, through the fields Zeabur reads. The plan's working object is a
/// `serde_json::Value` (see [`crate::json`]): a filter or a field outside the standard channel
/// reads, and stays in the object.
///
/// # Errors
///
/// When a field Zeabur reads has the wrong type. The error names the route and the field.
/// Reading it as a route without rules would let a plan miss its hostnames and backends.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn read_http_route(object: &Value) -> Result<HttpRoute, PlanError> {
    HttpRoute::from_value(object.clone()).map_err(|e| unreadable_route(&e.to_string()))
}

/// A refusal that names an `HTTPRoute` that does not read.
pub(crate) fn unreadable_route(message: &str) -> PlanError {
    error(ErrorKind::Invalid, "unreadable_route", message.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_ingress_whose_rules_do_not_read_is_an_error_not_no_hosts() {
        let ingress = json!({"kind": "Ingress", "spec": {"rules": {"host": "shop.example.com"}}});
        assert!(ingress_hosts(&ingress).is_err());
        assert!(RouteKind::Ingress.services(&ingress).is_err());
        let readable =
            json!({"kind": "Ingress", "spec": {"rules": [{"host": "shop.example.com"}]}});
        assert_eq!(ingress_hosts(&readable).unwrap(), ["shop.example.com"]);
    }
}
