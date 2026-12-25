//! The hosts a project's Ingresses and `HTTPRoute`s serve, for the list of projects.

use std::collections::BTreeMap;

use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_model::GATEWAY_GROUP;
use zeabur_model::http_route::HttpRoute;

use crate::views::ProjectDomain;

/// The domains of `project`, the main one first. A person often may read only its Ingresses, as
/// Kubernetes' `view` role grants; those are then its domains.
///
/// # Errors
///
/// When neither its Ingresses nor its `HTTPRoute`s could be read.
pub(super) async fn read(
    cluster: &dyn Cluster,
    project: &str,
) -> Result<Vec<ProjectDomain>, ClusterError> {
    let http_routes = ResourceRef::new(GATEWAY_GROUP, "v1", "httproutes", "HTTPRoute");
    let (ingresses, routes) = futures_util::join!(
        cluster.list::<Ingress>(Some(project)),
        cluster.list_raw(&http_routes, Some(project)),
    );
    let routes = match routes {
        Ok(list) => list.typed::<HttpRoute>(),
        // The Gateway API is not installed.
        Err(error) if error.is_not_found() => Ok(Vec::new()),
        Err(error) => Err(error),
    };
    match (ingresses, routes) {
        (Err(error), Err(_)) => Err(error),
        (ingresses, routes) => Ok(domains(
            &ingresses.unwrap_or_default(),
            &routes.unwrap_or_default(),
        )),
    }
}

/// Each host once, over HTTPS when any object serves it so.
fn domains(ingresses: &[Ingress], routes: &[HttpRoute]) -> Vec<ProjectDomain> {
    let of_ingresses = ingresses
        .iter()
        .filter_map(|i| i.spec.as_ref())
        .flat_map(|spec| {
            let https = |host: &String| {
                spec.tls
                    .iter()
                    .flatten()
                    .any(|tls| tls.hosts.iter().flatten().any(|h| h == host))
            };
            spec.rules
                .iter()
                .flatten()
                .filter_map(|rule| rule.host.as_ref())
                .map(move |host| (host, https(host)))
        });
    let of_routes = routes
        .iter()
        .flat_map(|route| route.spec.hostnames.iter().flatten())
        .map(|host| (host, true));
    let mut hosts: BTreeMap<&String, bool> = BTreeMap::new();
    for (host, https) in of_ingresses.chain(of_routes) {
        if !host.starts_with('*') {
            *hosts.entry(host).or_default() |= https;
        }
    }
    let mut hosts: Vec<(&String, bool)> = hosts.into_iter().collect();
    hosts.sort_by_key(|(host, _)| (host.split('.').count(), host.len()));
    hosts
        .into_iter()
        .map(|(host, https)| ProjectDomain {
            host: host.clone(),
            url: format!("{}://{host}", if https { "https" } else { "http" }),
        })
        .collect()
}
