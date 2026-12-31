//! What a plan writes to add, rename and remove a hostname of a domain's route. What it reads of
//! a route is in [`crate::route`].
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
use zeabur_model::http_route::HttpRoute;
use zeabur_model::{GATEWAY_GROUP, HttpRouteExt as _};

use crate::change::{CertificateSource, GatewayParent, RouteKind};
use crate::json::{ReadError, add, remove, replace, test};
use crate::plan::{
    ErrorKind, PlanError, Planner, error, http_route_target, ingress_target, route_json, to_json,
};
use crate::route::{read_http_route, read_ingress};
use crate::rules::route_labels;

/// A route to make for a hostname.
pub(crate) struct NewRoute<'a> {
    pub(crate) name: &'a str,
    pub(crate) hostname: &'a str,
    /// The workload the route is for, which its labels name.
    pub(crate) workload: &'a str,
    pub(crate) service: &'a str,
    pub(crate) port: i32,
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// Adds `hostname` to Ingress `object`, with the backend that sends to one of `services`.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn join_ingress(
        &mut self,
        object: &Ingress,
        hostname: &str,
        services: &BTreeSet<String>,
        certificate: Option<&CertificateSource>,
    ) -> Result<(), PlanError> {
        let name = object.metadata.name.as_deref().unwrap_or_default();
        Self::refuse_managed(&object.metadata, "Ingress", name)?;
        let backend = object
            .spec
            .iter()
            .flat_map(|s| s.rules.iter().flatten())
            .flat_map(|r| r.http.iter().flat_map(|h| &h.paths))
            .map(|p| &p.backend)
            .find(|b| {
                b.service
                    .as_ref()
                    .is_some_and(|s| services.contains(&s.name))
            })
            .ok_or_else(|| {
                error(
                    ErrorKind::NotFound,
                    "no_service",
                    format!("Ingress {name} does not route to the service."),
                )
            })?;
        let index = self.working(ingress_target(name), to_json(object)?);
        let rule = json!({"host": hostname, "http": {"paths": [
            {"path": "/", "pathType": "Prefix", "backend": to_json(backend)?}]}});
        let operation = if self.current(index).pointer("/spec/rules").is_some() {
            add("/spec/rules/-", rule)
        } else {
            add("/spec/rules", json!([rule]))
        };
        self.patch(index, vec![operation])?;
        self.secure(index, name, hostname, certificate)
    }

    /// Adds `hostname` to `HTTPRoute` `route`.
    pub(crate) fn join_http_route(
        &mut self,
        route: &HttpRoute,
        hostname: &str,
    ) -> Result<(), PlanError> {
        let name = route.route_name();
        Self::refuse_managed(&route.metadata, "HTTPRoute", name)?;
        if route.spec.hostnames.iter().flatten().next().is_none() {
            return Err(error(
                ErrorKind::Invalid,
                "route_matches_every_host",
                format!(
                    "HTTPRoute {name} lists no hostnames, so it already answers every host; adding one would narrow it."
                ),
            ));
        }
        let index = self.working(http_route_target(name), route_json(route));
        self.patch(index, vec![add("/spec/hostnames/-", json!(hostname))])
    }

    pub(crate) fn create_ingress(
        &mut self,
        route: &NewRoute<'_>,
        certificate: Option<&CertificateSource>,
    ) -> Result<(), PlanError> {
        let ingress = Ingress {
            metadata: ObjectMeta {
                name: Some(route.name.to_owned()),
                namespace: Some(self.input.snapshot.namespace.clone()),
                labels: route_labels(route.workload),
                ..ObjectMeta::default()
            },
            spec: Some(IngressSpec {
                rules: Some(vec![IngressRule {
                    host: Some(route.hostname.to_owned()),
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
        self.created(ingress_target(route.name), &ingress)?;
        let index = self.objects.len() - 1;
        self.secure(index, route.name, route.hostname, certificate)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn create_http_route(
        &mut self,
        route: &NewRoute<'_>,
        parent: &GatewayParent,
    ) -> Result<(), PlanError> {
        let mut parent_ref = json!({"name": parent.name, "namespace": parent.namespace});
        if let (Some(fields), Some(section)) = (parent_ref.as_object_mut(), &parent.section_name) {
            fields.insert("sectionName".to_owned(), json!(section));
        }
        let mut metadata = json!({"name": route.name, "namespace": self.input.snapshot.namespace});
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
                "hostnames": [route.hostname],
                "rules": [{"backendRefs": [{"name": route.service, "port": route.port}]}],
            },
        });
        self.created(http_route_target(route.name), &object)
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "what a plan reads of a route is in another module"
)]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
impl RouteKind {
    /// Refuses `feature`, which only an Ingress carries, on an `HTTPRoute`; `detail` says what to
    /// do instead.
    pub(crate) fn needs_ingress(self, feature: &str, detail: &str) -> Result<(), PlanError> {
        match self {
            Self::Ingress => Ok(()),
            Self::HttpRoute => Err(error(
                ErrorKind::Invalid,
                "feature_unsupported",
                format!("An HTTPRoute cannot take {feature}: {detail}"),
            )),
        }
    }

    /// The patch that renames `from` to `to` in `object`, and whether a `tls` entry changed.
    pub(crate) fn rename_host(
        self,
        object: &Value,
        from: &str,
        to: &str,
    ) -> Result<(Vec<PatchOperation>, bool), PlanError> {
        match self {
            Self::Ingress => {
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
                operations
                    .extend(tls.into_iter().map(|(at, h, _)| {
                        replace(&format!("/spec/tls/{at}/hosts/{h}"), json!(to))
                    }));
                Ok((operations, tls_changed))
            }
            Self::HttpRoute => {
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
        }
    }

    /// The patch that removes `hostname` from `object`; empty when it does not route it.
    pub(crate) fn remove_host(
        self,
        object: &Value,
        hostname: &str,
    ) -> Result<Vec<PatchOperation>, PlanError> {
        match self {
            Self::Ingress => {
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
                operations.extend(tls_hosts(object, hostname)?.into_iter().rev().map(
                    |(at, h, alone)| {
                        remove(&if alone {
                            format!("/spec/tls/{at}")
                        } else {
                            format!("/spec/tls/{at}/hosts/{h}")
                        })
                    },
                ));
                Ok(operations)
            }
            Self::HttpRoute => {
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
        }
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
