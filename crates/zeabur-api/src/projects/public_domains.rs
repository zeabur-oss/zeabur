//! The hosts a project's Ingresses and `HTTPRoute`s serve, for the list of projects.

use std::collections::BTreeMap;

use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::{Cluster, ClusterExt as _, ResourceRef};
use zeabur_model::GATEWAY_GROUP;
use zeabur_model::http_route::HttpRoute;

use crate::error::{list_of, list_read};
use crate::views::{ProjectDomain, unread};

/// The domains of a project.
pub(super) struct Found {
    /// The main one first.
    pub(super) items: Vec<ProjectDomain>,
    /// Why the Ingresses or the `HTTPRoute`s could not be read, which may have more.
    pub(super) unread: Option<Status>,
}

/// The domains of `project`. A person often may read only its Ingresses, as Kubernetes' `view`
/// role grants.
///
/// # Errors
///
/// When its Ingresses or its `HTTPRoute`s could not be read and the others have no domain.
pub(super) async fn read(cluster: &dyn Cluster, project: &str) -> Result<Found, Status> {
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
    let mut failed = None;
    let ingresses = ingresses.unwrap_or_else(|error| {
        failed = Some(unread(list_of::<Ingress>(Some(project)), error));
        Vec::new()
    });
    let routes = routes.unwrap_or_else(|error| {
        let request = list_read(GATEWAY_GROUP, "httproutes", Some(project));
        failed.get_or_insert_with(|| unread(request, error));
        Vec::new()
    });
    let items = domains(&ingresses, &routes);
    match failed {
        Some(error) if items.is_empty() => Err(error),
        unread => Ok(Found { items, unread }),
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
