//! The write side of a domain's route: one [`RouteBackend`] for each way to serve routes, a
//! Traefik Ingress or a Gateway API `HTTPRoute`. A feature one backend cannot carry is refused
//! with one code, `feature_unsupported`. Reads, tracing and ownership stay on [`RouteKind`].
//!
//! An Ingress lists a hostname in each of its `rules` and in its `tls` entries. An `HTTPRoute`
//! lists them in `hostnames`, and its certificates are on the Gateway's listener.

use std::collections::BTreeSet;

use json_patch::PatchOperation;
use k8s_openapi::api::networking::v1::{
    HTTPIngressPath, HTTPIngressRuleValue, Ingress, IngressBackend, IngressRule,
    IngressServiceBackend, IngressSpec, ServiceBackendPort,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::{Value, json};
use zeabur_model::GATEWAY_GROUP;

use crate::access::redirect_rule;
use crate::change::{CertificateSource, GatewayParent, RouteKind};
use crate::error_pages::shows_maintenance;
use crate::json::{ReadError, add, meta_of, remove, replace, test};
use crate::plan::{
    ErrorKind, PlanError, Planner, error, http_route_target, ingress_target, to_json,
};
use crate::route::{read_http_route, read_ingress};
use crate::rules::route_labels;

/// What a route may carry beyond its hostnames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feature {
    /// A certificate the person chooses for a hostname: an issuer, or their own.
    ChosenCertificate,
    /// A password the route asks for.
    BasicAuth,
    /// Pages the route shows in place of an error of its backend.
    ErrorPages,
    /// A list of the client addresses the route answers.
    IpAllow,
}

impl Feature {
    const fn name(self) -> &'static str {
        match self {
            Self::ChosenCertificate => "a chosen certificate",
            Self::BasicAuth => "basic auth",
            Self::ErrorPages => "error pages",
            Self::IpAllow => "an address limit",
        }
    }
}

/// The refusal of `feature` on a route `backend` writes; `detail` says what to do instead.
pub(crate) fn unsupported(feature: Feature, backend: &dyn RouteBackend, detail: &str) -> PlanError {
    error(
        ErrorKind::Invalid,
        "feature_unsupported",
        format!(
            "An {} cannot take {}: {detail}",
            backend.kind().kind_name(),
            feature.name()
        ),
    )
}

/// A hostname a route is to take.
pub(crate) struct NewHost<'a> {
    pub(crate) hostname: &'a str,
    /// The Services of the workload it sends to.
    pub(crate) services: &'a BTreeSet<String>,
    pub(crate) certificate: Option<&'a CertificateSource>,
}

/// A route to make for a hostname.
pub(crate) struct NewRoute<'a> {
    pub(crate) name: &'a str,
    /// The workload the route is for, which its labels name.
    pub(crate) workload: &'a str,
    pub(crate) service: &'a str,
    pub(crate) port: i32,
    /// The Gateway of an `HTTPRoute`.
    pub(crate) parent: Option<&'a GatewayParent>,
}

/// How one way to serve routes adds, renames and removes a hostname.
pub(crate) trait RouteBackend: Sync {
    fn kind(&self) -> RouteKind;

    fn supports(&self, feature: Feature) -> bool;

    /// Adds `host` to the existing route `object`, named `name`.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn join(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        object: Value,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError>;

    /// Makes `route` for `host`.
    fn create(
        &self,
        planner: &mut Planner<'_>,
        route: &NewRoute<'_>,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError>;

    /// The patch that renames `from` to `to` in `object`, and whether a `tls` entry changed.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn rename_host(
        &self,
        object: &Value,
        from: &str,
        to: &str,
    ) -> Result<(Vec<PatchOperation>, bool), PlanError>;

    /// The patch that removes `hostname` from `object`; empty when it does not route it.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn remove_host(&self, object: &Value, hostname: &str)
    -> Result<Vec<PatchOperation>, PlanError>;

    /// Whether `hostname` is all that `object` routes, so removing it deletes the route.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn is_last_host(&self, object: &Value, hostname: &str) -> Result<bool, PlanError>;

    /// Sends `hostname` of route `name` to `to`, or stops its redirect when `to` is `None`.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn redirect(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        object: Value,
        redirect: &Redirect<'_>,
    ) -> Result<(), PlanError>;

    /// Whether `hostname` of route `name` shows the maintenance page.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn in_maintenance(
        &self,
        planner: &Planner<'_>,
        name: &str,
        hostname: &str,
        object: &Value,
    ) -> Result<bool, PlanError>;

    /// Shows the maintenance page on `hostname` of route `name`, or stops it when `enabled` is
    /// false.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn maintenance(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        hostname: &str,
        object: Value,
        enabled: bool,
    ) -> Result<(), PlanError>;
}

/// A redirect of one hostname of a route.
pub(crate) struct Redirect<'a> {
    pub(crate) hostname: &'a str,
    /// The hostname it goes to; `None` stops the redirect.
    pub(crate) to: Option<&'a str>,
    pub(crate) permanent: bool,
}

/// The backend that writes routes of `kind`.
pub(crate) fn backend(kind: RouteKind) -> &'static dyn RouteBackend {
    match kind {
        RouteKind::Ingress => &TraefikIngress,
        RouteKind::HttpRoute => &GatewayApi,
    }
}

/// Ingress, as Traefik serves it. Each hostname is a rule, with its own `tls` entry.
pub(crate) struct TraefikIngress;

/// Gateway API `HTTPRoute`. Its hostnames are a list; its certificates are the listener's.
pub(crate) struct GatewayApi;

impl RouteBackend for TraefikIngress {
    fn kind(&self) -> RouteKind {
        RouteKind::Ingress
    }

    fn supports(&self, feature: Feature) -> bool {
        match feature {
            Feature::ChosenCertificate
            | Feature::BasicAuth
            | Feature::ErrorPages
            | Feature::IpAllow => true,
        }
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn join(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        object: Value,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError> {
        Planner::refuse_managed(&meta_of(&object)?, "Ingress", name)?;
        let backend = read_ingress(&object)?
            .spec
            .into_iter()
            .flat_map(|s| s.rules.into_iter().flatten())
            .flat_map(|r| r.http.into_iter().flat_map(|h| h.paths))
            .map(|p| p.backend)
            .find(|b| {
                b.service
                    .as_ref()
                    .is_some_and(|s| host.services.contains(&s.name))
            })
            .ok_or_else(|| {
                error(
                    ErrorKind::NotFound,
                    "no_service",
                    format!("Ingress {name} does not route to the service."),
                )
            })?;
        let index = planner.working(ingress_target(name), object);
        let has_rules = planner
            .objects
            .get(index)
            .and_then(|w| w.current.pointer("/spec/rules"))
            .is_some();
        let rule = json!({"host": host.hostname, "http": {"paths": [
            {"path": "/", "pathType": "Prefix", "backend": to_json(&backend)?}]}});
        let operation = if has_rules {
            add("/spec/rules/-", rule)
        } else {
            add("/spec/rules", json!([rule]))
        };
        planner.patch(index, vec![operation])?;
        planner.secure(index, name, host.hostname, host.certificate)
    }

    fn create(
        &self,
        planner: &mut Planner<'_>,
        route: &NewRoute<'_>,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError> {
        let ingress = Ingress {
            metadata: ObjectMeta {
                name: Some(route.name.to_owned()),
                namespace: Some(planner.input.snapshot.namespace.clone()),
                labels: route_labels(route.workload),
                ..ObjectMeta::default()
            },
            spec: Some(IngressSpec {
                rules: Some(vec![IngressRule {
                    host: Some(host.hostname.to_owned()),
                    http: Some(HTTPIngressRuleValue {
                        paths: vec![HTTPIngressPath {
                            path: Some("/".to_owned()),
                            path_type: "Prefix".to_owned(),
                            backend: IngressBackend {
                                service: Some(IngressServiceBackend {
                                    name: route.service.to_owned(),
                                    port: Some(ServiceBackendPort {
                                        name: None,
                                        number: Some(route.port),
                                    }),
                                }),
                                resource: None,
                            },
                        }],
                    }),
                }]),
                ..IngressSpec::default()
            }),
            ..Ingress::default()
        };
        planner.created(ingress_target(route.name), &ingress)?;
        let index = planner.objects.len() - 1;
        planner.secure(index, route.name, host.hostname, host.certificate)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn rename_host(
        &self,
        object: &Value,
        from: &str,
        to: &str,
    ) -> Result<(Vec<PatchOperation>, bool), PlanError> {
        let rules = read_ingress(object)?.spec.into_iter();
        let mut operations: Vec<PatchOperation> = rules
            .flat_map(|s| s.rules.into_iter().flatten())
            .enumerate()
            .filter(|(_, rule)| rule.host.as_deref() == Some(from))
            .flat_map(|(at, _)| {
                let path = format!("/spec/rules/{at}/host");
                [test(&path, json!(from)), replace(&path, json!(to))]
            })
            .collect();
        let tls = tls_hosts(object, from)?;
        let tls_changed = !tls.is_empty();
        operations.extend(
            tls.into_iter()
                .map(|(at, h, _)| replace(&format!("/spec/tls/{at}/hosts/{h}"), json!(to))),
        );
        Ok((operations, tls_changed))
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn remove_host(
        &self,
        object: &Value,
        hostname: &str,
    ) -> Result<Vec<PatchOperation>, PlanError> {
        let rules = read_ingress(object)?
            .spec
            .unwrap_or_default()
            .rules
            .unwrap_or_default();
        let mut operations: Vec<PatchOperation> = rules
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, rule)| rule.host.as_deref() == Some(hostname))
            .flat_map(|(at, _)| {
                [
                    test(&format!("/spec/rules/{at}/host"), json!(hostname)),
                    remove(&format!("/spec/rules/{at}")),
                ]
            })
            .collect();
        if operations.is_empty() {
            return Ok(operations);
        }
        operations.extend(
            tls_hosts(object, hostname)?
                .into_iter()
                .rev()
                .map(|(at, h, alone)| {
                    remove(&if alone {
                        format!("/spec/tls/{at}")
                    } else {
                        format!("/spec/tls/{at}/hosts/{h}")
                    })
                }),
        );
        Ok(operations)
    }

    /// Without its last rule, an Ingress with no default backend is invalid.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn is_last_host(&self, object: &Value, hostname: &str) -> Result<bool, PlanError> {
        let spec = read_ingress(object)?.spec.unwrap_or_default();
        let rules = spec.rules.unwrap_or_default();
        Ok(!rules.is_empty()
            && rules.iter().all(|r| r.host.as_deref() == Some(hostname))
            && spec.default_backend.is_none())
    }

    /// A Traefik `redirectRegex` Middleware the Ingress lists first. Needs Traefik.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn redirect(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        object: Value,
        redirect: &Redirect<'_>,
    ) -> Result<(), PlanError> {
        planner.refuse_without_traefik(&object, name)?;
        planner.redirect_ingress(name, &object, redirect)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn in_maintenance(
        &self,
        planner: &Planner<'_>,
        name: &str,
        hostname: &str,
        _object: &Value,
    ) -> Result<bool, PlanError> {
        Ok(planner.maintenance_ingress(name, hostname).is_some())
    }

    /// A maintenance Ingress, owned by the Ingress, that sends `hostname` to the page server.
    /// Needs Traefik.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn maintenance(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        hostname: &str,
        object: Value,
        enabled: bool,
    ) -> Result<(), PlanError> {
        if !enabled {
            return planner.delete_maintenance_ingress(name, hostname);
        }
        let server = planner.page_server()?;
        planner.refuse_without_traefik(&object, name)?;
        planner.start_ingress_maintenance(name, &object, hostname, &server)
    }
}

impl RouteBackend for GatewayApi {
    fn kind(&self) -> RouteKind {
        RouteKind::HttpRoute
    }

    fn supports(&self, feature: Feature) -> bool {
        match feature {
            Feature::ChosenCertificate
            | Feature::BasicAuth
            | Feature::ErrorPages
            | Feature::IpAllow => false,
        }
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn join(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        object: Value,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError> {
        Planner::refuse_managed(&meta_of(&object)?, "HTTPRoute", name)?;
        if read_http_route(&object)?
            .spec
            .hostnames
            .unwrap_or_default()
            .is_empty()
        {
            return Err(error(
                ErrorKind::Invalid,
                "route_matches_every_host",
                format!(
                    "HTTPRoute {name} lists no hostnames, so it already answers every host; adding one would narrow it."
                ),
            ));
        }
        let index = planner.working(http_route_target(name), object);
        planner.patch(index, vec![add("/spec/hostnames/-", json!(host.hostname))])
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn create(
        &self,
        planner: &mut Planner<'_>,
        route: &NewRoute<'_>,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError> {
        let parent = route.parent.ok_or_else(|| {
            error(
                ErrorKind::BadRequest,
                "no_gateway",
                "A new HTTPRoute needs a Gateway.",
            )
        })?;
        let mut parent_ref = json!({"name": parent.name, "namespace": parent.namespace});
        if let (Some(fields), Some(section)) = (parent_ref.as_object_mut(), &parent.section_name) {
            fields.insert("sectionName".to_owned(), json!(section));
        }
        let mut metadata =
            json!({"name": route.name, "namespace": planner.input.snapshot.namespace});
        if let (Some(fields), Some(labels)) =
            (metadata.as_object_mut(), route_labels(route.workload))
        {
            fields.insert("labels".to_owned(), json!(labels));
        }
        let object = json!({
            "apiVersion": format!("{GATEWAY_GROUP}/v1"),
            "kind": "HTTPRoute",
            "metadata": metadata,
            "spec": {
                "parentRefs": [parent_ref],
                "hostnames": [host.hostname],
                "rules": [{"backendRefs": [{"name": route.service, "port": route.port}]}],
            },
        });
        planner.created(http_route_target(route.name), &object)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn rename_host(
        &self,
        object: &Value,
        from: &str,
        to: &str,
    ) -> Result<(Vec<PatchOperation>, bool), PlanError> {
        let hostnames = read_http_route(object)?.spec.hostnames.unwrap_or_default();
        let operations = hostnames
            .iter()
            .enumerate()
            .filter(|(_, host)| *host == from)
            .flat_map(|(at, _)| {
                let path = format!("/spec/hostnames/{at}");
                [test(&path, json!(from)), replace(&path, json!(to))]
            })
            .collect();
        Ok((operations, false))
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn remove_host(
        &self,
        object: &Value,
        hostname: &str,
    ) -> Result<Vec<PatchOperation>, PlanError> {
        let hostnames = read_http_route(object)?.spec.hostnames.unwrap_or_default();
        Ok(hostnames
            .iter()
            .position(|v| v == hostname)
            .map_or_else(Vec::new, |at| {
                vec![
                    test(&format!("/spec/hostnames/{at}"), json!(hostname)),
                    remove(&format!("/spec/hostnames/{at}")),
                ]
            }))
    }

    /// Without hostnames, an `HTTPRoute` answers every host.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn is_last_host(&self, object: &Value, hostname: &str) -> Result<bool, PlanError> {
        let hostnames = read_http_route(object)?.spec.hostnames.unwrap_or_default();
        Ok(matches!(hostnames.as_slice(), [only] if only == hostname))
    }

    /// A `RequestRedirect` filter, on a route of the hostname's own.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn redirect(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        object: Value,
        redirect: &Redirect<'_>,
    ) -> Result<(), PlanError> {
        let (name, object) = planner.own_http_route(name, object, redirect.hostname)?;
        planner.redirect_http_route(&name, &object, redirect)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn in_maintenance(
        &self,
        planner: &Planner<'_>,
        _name: &str,
        _hostname: &str,
        object: &Value,
    ) -> Result<bool, PlanError> {
        Ok(shows_maintenance(
            &read_http_route(object)?,
            planner.page_server().ok().as_ref(),
        ))
    }

    /// The page server's backend weighs all, on a route of the hostname's own; a redirect would
    /// hide it.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn maintenance(
        &self,
        planner: &mut Planner<'_>,
        name: &str,
        hostname: &str,
        object: Value,
        enabled: bool,
    ) -> Result<(), PlanError> {
        if !enabled {
            return planner.restore_backends(name, &object, &planner.page_server()?);
        }
        if redirect_rule(&read_http_route(&object)?).is_some() {
            return Err(error(
                ErrorKind::Conflict,
                "redirecting",
                format!(
                    "{hostname} redirects, so nobody would see the maintenance page; stop the redirect first."
                ),
            ));
        }
        let server = planner.page_server()?;
        let (name, object) = planner.own_http_route(name, object, hostname)?;
        planner.weigh_backends(&name, &object, &server)
    }
}

/// Each `tls` entry of Ingress `object` that lists `hostname`: the entry's index, the host's index
/// in it, and whether it is the entry's only host.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn tls_hosts(object: &Value, hostname: &str) -> Result<Vec<(usize, usize, bool)>, ReadError> {
    let tls = read_ingress(object)?.spec.unwrap_or_default().tls;
    Ok(tls
        .iter()
        .flatten()
        .enumerate()
        .filter_map(|(at, tls)| {
            let hosts = tls.hosts.as_deref().unwrap_or_default();
            hosts
                .iter()
                .position(|v| v == hostname)
                .map(|h| (at, h, hosts.len() == 1))
        })
        .collect())
}
