//! A port-forward to a Service that only the cluster reaches.
//!
//! This computer reaches it through kube-apiserver with the person's own rights
//! (`pods/portforward`), as `kubectl port-forward` does: to a ready pod of the Service, at the
//! pod's port for the Service port.

use k8s_openapi::api::core::v1::Service;
use k8s_openapi::api::discovery::v1::EndpointSlice;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_core::problem::Denied;

use crate::objects::ResourceRef;
use crate::port::{Cluster, ClusterError, ClusterExt as _};

/// A port of a pod, which a port-forward connects to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodPort {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod's name.
    pub pod: String,
    /// The pod's port.
    pub port: u16,
}

impl PodPort {
    /// The right a port-forward to this pod needs: `create` on `pods/portforward`.
    #[must_use]
    pub fn right(&self) -> Denied {
        Denied {
            verb: "create".to_owned(),
            group: String::new(),
            resource: "pods/portforward".to_owned(),
            name: Some(self.pod.clone()),
            namespace: Some(self.namespace.clone()),
        }
    }
}

/// Why a Service has no pod to forward to.
#[derive(Debug, thiserror::Error)]
pub enum NoPod {
    /// The Service could not be read (`get services`).
    #[error("{0}")]
    Service(ClusterError),
    /// Its `EndpointSlices` could not be read (`list endpointslices`).
    #[error("{0}")]
    Slices(ClusterError),
    /// The Service has no such port.
    #[error("the Service has no port {0}")]
    NoPort(u16),
    /// No pod of the Service is ready.
    #[error("no pod of the Service is ready")]
    NotReady,
}

/// A ready pod behind port `port` of Service `name` in `namespace`, read as the person (`get`
/// on the Service, `list` on `EndpointSlices`), and the pod's port for it.
///
/// # Errors
///
/// When a read fails, the Service has no such port, or none of its pods is ready.
pub async fn ready_pod(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
    port: u16,
) -> Result<PodPort, NoPod> {
    let service: Service = cluster
        .get_object(&ResourceRef::of::<Service>(), Some(namespace), name)
        .await
        .and_then(|found| {
            found
                .ok_or_else(|| ClusterError::Decode("the Service API is not served".to_owned()))?
                .try_parse()
                .map_err(|e| ClusterError::Decode(e.to_string()))
        })
        .map_err(NoPod::Service)?;
    let entry = service
        .spec
        .and_then(|s| s.ports)
        .unwrap_or_default()
        .into_iter()
        .find(|p| i32::from(port) == p.port)
        .ok_or(NoPod::NoPort(port))?;
    let slices: Vec<EndpointSlice> = cluster.list(Some(namespace)).await.map_err(NoPod::Slices)?;
    slices
        .into_iter()
        .filter(|slice| {
            slice
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("kubernetes.io/service-name"))
                .is_some_and(|n| n == name)
        })
        .find_map(|slice| {
            let target = slice
                .ports
                .unwrap_or_default()
                .into_iter()
                .find(|p| p.name == entry.name)
                .and_then(|p| p.port)
                .or(match entry.target_port {
                    Some(IntOrString::Int(port)) => Some(port),
                    _ => None,
                })
                .and_then(|p| u16::try_from(p).ok())?;
            let pod = slice
                .endpoints
                .into_iter()
                .filter(|e| e.conditions.as_ref().and_then(|c| c.ready) != Some(false))
                .filter_map(|e| e.target_ref)
                .find(|r| r.kind.as_deref() == Some("Pod"))
                .and_then(|r| r.name)?;
            Some(PodPort {
                namespace: namespace.to_owned(),
                pod,
                port: target,
            })
        })
        .ok_or(NoPod::NotReady)
}
