use std::collections::BTreeSet;

use json_patch::PatchOperation;
use k8s_openapi::api::networking::v1::{Ingress, IngressTLS};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::{Value, json};
use zeabur_graph::maintenance_of;
use zeabur_model::{HttpRouteExt, ParentKey, WorkloadRef, http_route as httproutes, tls_entry};

use super::{ErrorKind, PlanError, Planner, error, route_json, to_json};
use crate::access::redirect_rule;
use crate::certificates::{CLUSTER_ISSUER, ISSUER, issued_secret_name, tls_of};
use crate::change::{
    AddDomainChange, CertificateSource, GatewayParent, HttpOnlyReason, ObjectName, RouteKind,
    RouteRef, Warning,
};
use crate::checks::ResourceRef;
use crate::error_pages::shows_maintenance;
use crate::json::{add, meta_of, pointer};
use crate::route_backend::{Feature, NewHost, NewRoute, backend, unsupported};
use crate::rules::{free_name, route_name, validate_hostname};

fn listener_mismatch(gateways: &str, hostname: &str) -> PlanError {
    error(
        ErrorKind::Invalid,
        "listener_hostname_mismatch",
        format!("No listener of Gateway {gateways} serves {hostname}."),
    )
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl<'a> Planner<'a> {
    /// Stops a plan that needs what the `HTTPRoutes` that do not read would say: `what` it could
    /// not tell about them.
    ///
    /// # Errors
    ///
    /// When a route of the project does not read; the error names each.
    pub(crate) fn refuse_unreadable_routes(&self, what: &str) -> Result<(), PlanError> {
        let names: Vec<&str> = self
            .input
            .http_routes
            .iter()
            .filter(|r| !r.spec_reads())
            .map(HttpRouteExt::route_name)
            .collect();
        if names.is_empty() {
            return Ok(());
        }
        Err(error(
            ErrorKind::Invalid,
            "unreadable_route",
            format!(
                "HTTPRoute {} does not read, so Zeabur cannot tell {what}. Fix the route with kubectl first.",
                names.join(", ")
            ),
        ))
    }

    /// Refuses when the project's `resource` was not read, so that `effect` follows: what was not
    /// read is not absent.
    pub(crate) fn refuse_unread(&self, resource: &str, effect: &str) -> Result<(), PlanError> {
        let unread = self.input.reads.unreadable.iter();
        let mut of = unread.filter(|status| status.resource() == resource);
        of.next().map_or(Ok(()), |status| {
            Err(error(
                ErrorKind::Unavailable,
                "unread",
                format!(
                    "Zeabur could not read the project's {resource}, so {effect}. {}",
                    status.message
                ),
            ))
        })
    }

    fn hostname_in_use(&self, hostname: &str) -> bool {
        let ingress = self.input.snapshot.ingresses.iter().any(|i| {
            i.spec
                .iter()
                .flat_map(|s| s.rules.iter().flatten())
                .any(|r| r.host.as_deref() == Some(hostname))
        });
        ingress
            || self
                .input
                .http_routes
                .iter()
                .any(|r| r.spec.hostnames.iter().flatten().any(|h| h == hostname))
    }

    /// A split keeps the original route and gives the moved hostname a free name.
    pub(crate) fn own_route_name(
        &self,
        services: &BTreeSet<String>,
        fallback: &str,
        hostname: &str,
    ) -> String {
        let workload = self.behind(services).into_iter().next();
        let base = route_name(
            workload.as_ref().map_or(fallback, |w| w.name.as_str()),
            hostname,
        );
        self.free_route_name(&base, "")
    }

    /// [`free_name`] among the names of the routes, those that the plan writes included.
    pub(crate) fn free_route_name(&self, base: &str, suffix: &str) -> String {
        let mut taken: BTreeSet<&str> = self
            .input
            .snapshot
            .ingresses
            .iter()
            .filter_map(|i| i.metadata.name.as_deref())
            .chain(self.input.http_routes.iter().map(HttpRouteExt::route_name))
            .collect();
        taken.extend(
            self.objects
                .iter()
                .filter(|w| matches!(w.target.kind.as_str(), "Ingress" | "HTTPRoute"))
                .map(|w| w.target.name.as_str()),
        );
        free_name(base, suffix, |name| taken.contains(name))
    }

    /// The workloads behind Services `services`.
    pub(crate) fn behind(&self, services: &BTreeSet<String>) -> Vec<WorkloadRef> {
        self.project
            .services
            .iter()
            .filter(|s| s.endpoint_names.iter().any(|e| services.contains(e)))
            .map(|s| WorkloadRef {
                kind: s.workload.kind,
                name: s.workload.name.clone(),
            })
            .collect()
    }

    #[expect(clippy::too_many_lines, reason = "one change kind, read top to bottom")]
    pub(super) fn add_domain(&mut self, change: &AddDomainChange) -> Result<(), PlanError> {
        let reference = &change.workload;
        let certificate = change.certificate.as_ref();
        let hostname = change.hostname.to_ascii_lowercase();
        validate_hostname(&hostname).map_err(|r| {
            error(
                ErrorKind::BadRequest,
                &r.0,
                format!("{hostname:?} is not a hostname."),
            )
        })?;
        let gateway = backend(RouteKind::HttpRoute);
        if change.ingress && change.parent.is_some() {
            return Err(error(
                ErrorKind::BadRequest,
                "conflicting_routes",
                "Choose either Ingress or a Gateway.",
            ));
        }
        if change.parent.is_some()
            && certificate.is_some()
            && !gateway.supports(Feature::ChosenCertificate)
        {
            return Err(unsupported(
                Feature::ChosenCertificate,
                gateway,
                "its certificate comes from the Gateway's listener. Choose a certificate only for \
                 a domain on an Ingress.",
            ));
        }
        self.workload(reference)?;
        let endpoints: Vec<(String, Option<i32>)> = self
            .project
            .services
            .iter()
            .find(|s| s.workload.kind == reference.kind && s.workload.name == reference.name)
            .map_or_else(Vec::new, |s| {
                self.project
                    .endpoints_of(s)
                    .map(|e| (e.name.clone(), e.ports.first().map(|p| p.port)))
                    .collect()
            });
        let Some((service, port)) = endpoints.first().cloned() else {
            return Err(error(
                ErrorKind::Invalid,
                "no_service",
                format!(
                    "{} has no Kubernetes Service, so nothing can route to it; add a port first.",
                    reference.name
                ),
            ));
        };
        self.refuse_unreadable_routes("which hostnames it routes")?;
        if self.hostname_in_use(&hostname) {
            return Err(error(
                ErrorKind::Conflict,
                "domain_exists",
                format!("{hostname} already routes somewhere in this project."),
            ));
        }
        let parent = Self::new_route_parent(change);
        if let Some(parent) = parent {
            self.check_parent(parent, &hostname)?;
        }
        match certificate {
            Some(CertificateSource::Issuer { name }) => {
                self.check_chosen_issuer(name, &hostname)?;
            }
            Some(CertificateSource::Own { .. }) => {
                self.checked(&hostname)?;
            }
            None => {}
        }
        self.impact.insert(reference.clone());
        let names: BTreeSet<String> = endpoints.iter().map(|(n, _)| n.clone()).collect();
        let host = NewHost {
            hostname: &hostname,
            services: &names,
            certificate,
        };
        let new = NewRoute {
            name: &self.free_route_name(&route_name(&reference.name, &hostname), ""),
            workload: &reference.name,
            service: &service,
            port: port.unwrap_or(80),
            parent,
        };
        if let Some(parent) = parent {
            if let Some(route) = self.joinable_http_route(&names, &hostname, Some(parent)) {
                return gateway.join(self, route.route_name(), route_json(route), &host);
            }
            return gateway.create(self, &new, &host);
        }
        let joins = |i: &Ingress| match certificate {
            None => true,
            Some(CertificateSource::Issuer { name }) => {
                i.metadata
                    .annotations
                    .as_ref()
                    .and_then(|a| a.get(CLUSTER_ISSUER))
                    == Some(name)
            }
            Some(CertificateSource::Own { .. }) => false,
        };
        // An Ingress that already routes to the workload.
        let ingress = self
            .input
            .snapshot
            .ingresses
            .iter()
            .filter(|i| joins(i) && maintenance_of(i).is_none())
            .filter(|i| !self.deletes("Ingress", i.metadata.name.as_deref().unwrap_or_default()))
            .find(|i| {
                i.spec
                    .iter()
                    .flat_map(|s| s.rules.iter().flatten())
                    .flat_map(|r| r.http.iter().flat_map(|h| h.paths.iter()))
                    .any(|p| {
                        p.backend
                            .service
                            .as_ref()
                            .is_some_and(|s| names.contains(&s.name))
                    })
            })
            .cloned();
        if let Some(object) = ingress {
            let name = object.metadata.name.clone().unwrap_or_default();
            return backend(RouteKind::Ingress).join(self, &name, to_json(&object)?, &host);
        }
        // An HTTPRoute that already routes to the workload, when it can take the certificate.
        if !change.ingress
            && certificate.is_none_or(|_| gateway.supports(Feature::ChosenCertificate))
            && let Some(route) = self.joinable_http_route(&names, &hostname, None)
        {
            return gateway.join(self, route.route_name(), route_json(route), &host);
        }
        backend(RouteKind::Ingress).create(self, &new, &host)
    }

    /// The Gateway of a new domain's `HTTPRoute`; without one the domain joins or gets an Ingress.
    /// This is the one place that picks the kind of a new route: to prefer `HTTPRoute`, return a
    /// default Gateway here.
    const fn new_route_parent(change: &AddDomainChange) -> Option<&GatewayParent> {
        change.parent.as_ref()
    }

    /// Refuses `parent` when the Gateways could be read and none of its listeners accepts a
    /// route from the project for `hostname`.
    fn check_parent(&mut self, parent: &GatewayParent, hostname: &str) -> Result<(), PlanError> {
        let Some(gateways) = self.input.cluster.gateways else {
            self.warn_gateways_unknown();
            return Ok(());
        };
        let shown = format!("{}/{}", parent.namespace, parent.name);
        let Some(gateway) = gateways
            .iter()
            .find(|g| g.namespace == parent.namespace && g.name == parent.name)
            .filter(|g| {
                parent
                    .section_name
                    .as_ref()
                    .is_none_or(|s| g.listeners.iter().any(|l| l.name == *s))
            })
        else {
            return Err(error(
                ErrorKind::Invalid,
                "gateway_refuses_route",
                format!("Gateway {shown} does not accept routes from this project."),
            ));
        };
        if !gateway.serves(parent.section_name.as_deref(), None, hostname) {
            return Err(listener_mismatch(&shown, hostname));
        }
        Ok(())
    }

    /// An `HTTPRoute` that sends to Services `names` and can take `hostname`: attached to
    /// `parent` when given, and not showing the maintenance page or redirecting, as the new
    /// hostname would do the same. A route whose Gateway listeners cannot serve the hostname is
    /// left out, as Gateway API ignores such a hostname.
    fn joinable_http_route(
        &mut self,
        names: &BTreeSet<String>,
        hostname: &str,
        parent: Option<&GatewayParent>,
    ) -> Option<&'a httproutes::HttpRoute> {
        let namespace = self.input.snapshot.namespace.as_str();
        let server = self.page_server().ok();
        for route in self.input.http_routes {
            if self.deletes("HTTPRoute", route.route_name())
                || !route.routes_to(|name| names.contains(name))
                || redirect_rule(route).is_some()
                || shows_maintenance(route, server.as_ref())
            {
                continue;
            }
            if let Some(p) = parent {
                let matches = route.spec.parent_refs.iter().flatten().any(|r| {
                    ParentKey::from(r).gateway(namespace)
                        == Some((p.namespace.as_str(), p.name.as_str()))
                        && r.section_name == p.section_name
                        && self.input.cluster.gateways.is_none_or(|gateways| {
                            gateways.iter().any(|g| {
                                g.namespace == p.namespace
                                    && g.name == p.name
                                    && g.serves(r.section_name.as_deref(), r.port, hostname)
                            })
                        })
                });
                if matches {
                    return Some(route);
                }
            } else if self.listeners_serve(route, hostname).is_ok() {
                return Some(route);
            }
        }
        None
    }

    /// One warning, however many routes were looked at.
    fn warn_gateways_unknown(&mut self) {
        if !self.warnings.contains(&Warning::GatewaysUnknown) {
            self.warnings.push(Warning::GatewaysUnknown);
        }
    }

    /// Refuse only when the Gateways were read and no listener serves the name.
    fn listeners_serve(
        &mut self,
        route: &httproutes::HttpRoute,
        hostname: &str,
    ) -> Result<(), PlanError> {
        let namespace = self.input.snapshot.namespace.as_str();
        let mut refused = Vec::new();
        for parent in route.spec.parent_refs.iter().flatten() {
            let Some((ns, name)) = ParentKey::from(parent).gateway(namespace) else {
                continue;
            };
            let Some(gateways) = self.input.cluster.gateways else {
                self.warn_gateways_unknown();
                return Ok(());
            };
            if gateways.iter().any(|g| {
                g.namespace == ns
                    && g.name == name
                    && g.serves(parent.section_name.as_deref(), parent.port, hostname)
            }) {
                return Ok(());
            }
            refused.push(format!("{ns}/{name}"));
        }
        if refused.is_empty() {
            return Ok(());
        }
        Err(listener_mismatch(&refused.join(", "), hostname))
    }

    /// Lists `hostname` for HTTPS on Ingress `index`, with the certificate the person chose.
    pub(crate) fn secure(
        &mut self,
        index: usize,
        ingress: &str,
        hostname: &str,
        certificate: Option<&CertificateSource>,
    ) -> Result<(), PlanError> {
        match certificate {
            None => {
                let operations = self.https(index, ingress, hostname)?;
                self.patch(index, operations)
            }
            Some(CertificateSource::Issuer { name }) => {
                self.use_issuer(index, ingress, hostname, name)
            }
            Some(CertificateSource::Own { .. }) => self.use_own(index, ingress, hostname),
        }
    }

    /// The operations that list `hostname` for HTTPS on Ingress `index` (named `ingress`), where
    /// cert-manager can issue its certificate: through the issuer the Ingress names, else the
    /// chart's `ClusterIssuer` when the Ingress lists no certificates of its own. The hostname
    /// gets its own `tls` entry, so a host whose DNS is not ready does not hold up the others'
    /// renewals; the Secret is `<ingress>-tls` while that is free, as a new service's is.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn https(
        &mut self,
        index: usize,
        ingress: &str,
        hostname: &str,
    ) -> Result<Vec<PatchOperation>, PlanError> {
        let current = self.current(index);
        let annotations = meta_of(current)?.annotations;
        let named = annotations
            .as_ref()
            .and_then(|a| a.get(CLUSTER_ISSUER).or_else(|| a.get(ISSUER)))
            .cloned();
        let tls = tls_of(current)?;
        let mut operations = Vec::new();
        if named.is_none() && tls_entry(&tls, hostname).is_some() {
            return Ok(operations);
        }
        let unfit = named
            .as_deref()
            .or(self.input.settings.cluster_issuer)
            .filter(|issuer| !self.issuer_fits(issuer, hostname));
        if unfit.is_some() {
            self.warnings.push(Warning::HttpOnly {
                hostname: hostname.to_owned(),
                reason: HttpOnlyReason::WildcardNeedsDns01,
                route: None,
            });
            return Ok(operations);
        }
        let issuer = match (named, self.input.settings.cluster_issuer) {
            (Some(issuer), _) => issuer,
            (None, _) if !tls.is_empty() => {
                self.warnings.push(Warning::HttpOnly {
                    hostname: hostname.to_owned(),
                    reason: HttpOnlyReason::CertificatesElsewhere,
                    route: Some(ingress.to_owned()),
                });
                return Ok(operations);
            }
            (None, Some(issuer)) => {
                operations.push(if annotations.is_some() {
                    add(
                        &pointer(&["metadata", "annotations", CLUSTER_ISSUER]),
                        json!(issuer),
                    )
                } else {
                    add("/metadata/annotations", json!({ CLUSTER_ISSUER: issuer }))
                });
                issuer.to_owned()
            }
            (None, None) => {
                self.warnings.push(Warning::HttpOnly {
                    hostname: hostname.to_owned(),
                    reason: HttpOnlyReason::NoIssuer,
                    route: None,
                });
                return Ok(operations);
            }
        };
        let secret = issued_secret_name(ingress, hostname, &tls);
        let entry = to_json(&IngressTLS {
            hosts: Some(vec![hostname.to_owned()]),
            secret_name: Some(secret),
        })?;
        operations.push(if current.pointer("/spec/tls").is_some() {
            add("/spec/tls/-", entry)
        } else {
            add("/spec/tls", json!([entry]))
        });
        self.warnings.push(Warning::HttpsCertificate {
            hostname: hostname.to_owned(),
            issuer,
        });
        Ok(operations)
    }

    /// The route object `route`, its metadata and the Services it routes to.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn route(
        &self,
        route: &RouteRef,
    ) -> Result<(Value, ObjectMeta, BTreeSet<String>), PlanError> {
        let ResourceRef {
            group, resource, ..
        } = route.kind.resource();
        self.refuse_unread(
            &format!("{resource}.{group}"),
            &format!("it cannot change {}", route.name),
        )?;
        let named = |meta: &ObjectMeta| meta.name.as_deref() == Some(route.name.as_str());
        let object = match route.kind {
            RouteKind::Ingress => self
                .input
                .snapshot
                .ingresses
                .iter()
                .find(|i| named(&i.metadata))
                .map(to_json)
                .transpose()?,
            RouteKind::HttpRoute => {
                let found = self.input.http_routes.iter().find(|r| named(&r.metadata));
                if let Some(unread) = found.filter(|r| !r.spec_reads()) {
                    return Err(error(
                        ErrorKind::Invalid,
                        "unreadable_route",
                        format!(
                            "HTTPRoute {} does not read ({}), so Zeabur cannot change it. Fix the route with kubectl first.",
                            route.name,
                            unread
                                .errors
                                .iter()
                                .flat_map(zeabur_model::Status::causes)
                                .map(|c| c.field.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
                found.map(route_json)
            }
        }
        .ok_or_else(|| {
            error(
                ErrorKind::NotFound,
                "unknown_route",
                format!("There is no route named {}.", route.name),
            )
        })?;
        let services = route.kind.services(&object)?;
        let meta = meta_of(&object)?;
        Ok((object, meta, services))
    }

    fn route_index(&mut self, route: &RouteRef) -> Result<usize, PlanError> {
        let (object, meta, services) = self.route(route)?;
        Self::refuse_managed(&meta, route.kind.kind_name(), &route.name)?;
        let behind = self.behind(&services);
        self.impact.extend(behind);
        let index = self.working(route.kind.target(&route.name), object);
        Ok(index)
    }

    pub(super) fn rename_domain(
        &mut self,
        route: &RouteRef,
        from: &str,
        to: &str,
    ) -> Result<(), PlanError> {
        let to = to.to_ascii_lowercase();
        validate_hostname(&to).map_err(|r| {
            error(
                ErrorKind::BadRequest,
                &r.0,
                format!("{to:?} is not a hostname."),
            )
        })?;
        self.refuse_unreadable_routes("which hostnames it routes")?;
        if self.hostname_in_use(&to) {
            return Err(error(
                ErrorKind::Conflict,
                "domain_exists",
                format!("{to} already routes somewhere in this project."),
            ));
        }
        let index = self.route_index(route)?;
        let (operations, tls_changed) =
            backend(route.kind).rename_host(self.current(index), from, &to)?;
        if operations.is_empty() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_host",
                format!("{} does not route {from}.", route.name),
            ));
        }
        if route.kind == RouteKind::HttpRoute {
            self.listeners_serve(&crate::json::read(self.current(index))?, &to)?;
        }
        if tls_changed {
            self.warnings.push(Warning::TlsHostChanged {
                route: route.name.clone(),
                hostname: to,
            });
        }
        self.patch(index, operations)?;
        self.end_maintenance_ingress(route, from)
    }

    pub(crate) fn remove_domain(
        &mut self,
        route: &RouteRef,
        hostname: &str,
    ) -> Result<(), PlanError> {
        if self.last_host(route, hostname)? {
            return self.delete_route(route, hostname);
        }
        let index = self.route_index(route)?;
        let operations = backend(route.kind).remove_host(self.current(index), hostname)?;
        if operations.is_empty() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_host",
                format!("{} does not route {hostname}.", route.name),
            ));
        }
        let removals_only = self.host_removals.contains(&index)
            || self
                .objects
                .get(index)
                .is_some_and(|w| w.original.is_some() && w.operations.is_empty() && !w.deleted);
        self.patch(index, operations)?;
        if removals_only {
            self.host_removals.insert(index);
        }
        self.end_maintenance_ingress(route, hostname)
    }

    /// Whether `hostname` is all that `route` routes, after the edits so far.
    fn last_host(&self, route: &RouteRef, hostname: &str) -> Result<bool, PlanError> {
        let target = route.kind.target(&route.name);
        let current = match self.objects.iter().find(|w| w.target == target) {
            Some(working) => working.current.clone(),
            None => self.route(route)?.0,
        };
        backend(route.kind).is_last_host(&current, hostname)
    }

    /// Deletes `route`, whose last hostname is `hostname`. The garbage collector deletes the
    /// maintenance Ingress it owns.
    fn delete_route(&mut self, route: &RouteRef, hostname: &str) -> Result<(), PlanError> {
        let (_, _, services) = self.route(route)?;
        let target = route.kind.target(&route.name);
        let removals = self
            .objects
            .iter()
            .position(|w| w.target == target)
            .filter(|index| self.host_removals.remove(index));
        self.delete_object(&route.kind.resource(), &route.name, None, removals)?;
        let behind = self.behind(&services);
        self.impact.extend(behind);
        self.warnings.push(Warning::RouteDeleted {
            route: ObjectName::of(route.kind.kind_name(), &route.name),
            hostname: hostname.to_owned(),
        });
        Ok(())
    }
}
