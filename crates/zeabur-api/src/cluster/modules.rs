//! Reading what the integrations (`zeabur-modules`) need.
//!
//! Modules declare the resources they read and never read themselves: this module reads them as
//! the person, cluster-wide, discovery first (see `zeabur_kube::objects`), and hands a module the
//! objects, "not installed", or the refusal as an [`zeabur_core::problem::Status`].

use std::time::Duration;

use zeabur_catalog::{Component, ComponentRef};
use zeabur_core::problem::Status;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, DynamicObject};
use zeabur_modules::Reading;

/// How long a `metrics.k8s.io` read may take. metrics-server answers in milliseconds; when
/// kube-apiserver cannot reach it, it answers only after about a minute, and the pages that show
/// usage beside other reads would wait with it.
const METRICS_DEADLINE: Duration = Duration::from_secs(5);

/// Reads one resource a module needs, cluster-wide, as the person.
///
/// # Errors
///
/// When kube-apiserver cannot be reached or answers with an error other than a refusal.
pub(crate) async fn read(
    cluster: &dyn Cluster,
    read: &zeabur_modules::Read,
) -> Result<Reading<Status>, ClusterError> {
    read_in(cluster, read, None).await
}

/// Reads one resource a module needs, in `namespace` (cluster-wide for `None`), as the person.
///
/// # Errors
///
/// When kube-apiserver cannot be reached or answers with an error other than a refusal.
pub(crate) async fn read_in(
    cluster: &dyn Cluster,
    read: &zeabur_modules::Read,
    namespace: Option<&str>,
) -> Result<Reading<Status>, ClusterError> {
    let resource = read.resource();
    match cluster.list_objects(&resource, namespace).await {
        Ok(Some(objects)) => Ok(Reading::Objects(objects)),
        Ok(None) => Ok(Reading::NotInstalled(Status::not_found(
            read.group,
            read.resource,
        ))),
        Err(error) => Ok(Reading::Refused(
            error.into_unreadable(resource.listed_in(namespace))?.into(),
        )),
    }
}

/// Reads metrics-server's `read` like [`read_in`], or fails after [`METRICS_DEADLINE`].
///
/// # Errors
///
/// As [`read_in`], and when the read takes longer than the deadline.
pub(crate) async fn read_metrics(
    cluster: &dyn Cluster,
    read: &zeabur_modules::Read,
    namespace: Option<&str>,
) -> Result<Reading<Status>, ClusterError> {
    tokio::time::timeout(METRICS_DEADLINE, read_in(cluster, read, namespace))
        .await
        .unwrap_or_else(|_| {
            Err(ClusterError::Transport(format!(
                "{} did not answer within {} seconds",
                read.group,
                METRICS_DEADLINE.as_secs()
            )))
        })
}

/// What a [`read_metrics`] gave, parsed, or why it gave nothing: `404` when metrics-server is not
/// installed.
#[expect(
    clippy::disallowed_types,
    reason = "a module's read answers objects of any kind"
)]
pub(crate) fn measured<T>(
    read: Result<Reading<Status>, ClusterError>,
    parse: impl FnOnce(&[DynamicObject]) -> Result<T, ClusterError>,
) -> Result<T, Status> {
    let unread = |error| match error {
        ClusterError::Status(status) => status,
        ClusterError::Transport(message) => Status::from_code(503, message),
        ClusterError::Decode(message) | ClusterError::InvalidName(message) => {
            Status::from_code(502, message)
        }
    };
    match read {
        Ok(Reading::Objects(objects)) => parse(&objects).map_err(unread),
        Ok(Reading::NotInstalled(_)) => Err(Status::from_code(
            404,
            "metrics-server is not installed: the cluster does not serve metrics.k8s.io.",
        )),
        Ok(Reading::Refused(refusal)) => Err(refusal),
        Err(error) => Err(unread(error)),
    }
}

/// The catalogue component that installs `module`.
pub(crate) fn component(
    catalogue: &[Component],
    module: &zeabur_modules::Module,
) -> Option<ComponentRef> {
    zeabur_catalog::component_ref(catalogue, module.component?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_module_names_a_component_of_the_catalogue() {
        let catalogue = zeabur_catalog::catalogue(&zeabur_catalog::api::fixture().unwrap());
        for module in zeabur_modules::modules() {
            if let Some(id) = module.component {
                assert!(
                    super::component(&catalogue, module).is_some(),
                    "{}: {id}",
                    module.id
                );
            }
        }
    }
}
