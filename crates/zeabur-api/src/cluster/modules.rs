//! Reading what the integrations (`zeabur-modules`) need.
//!
//! Modules declare the resources they read and never read themselves: this module reads them as
//! the person, cluster-wide, discovery first (see `zeabur_kube::objects`), and hands a module the
//! objects, "not installed", or the refusal as an [`crate::views::UnreadableView`].

use std::time::Duration;

use zeabur_catalog::{Component, ComponentRef};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::{Cluster, ClusterError};

use crate::error::ApiError;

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
) -> Result<zeabur_modules::Reading<crate::views::UnreadableView>, ClusterError> {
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
) -> Result<zeabur_modules::Reading<crate::views::UnreadableView>, ClusterError> {
    let resource = read.resource();
    match cluster.list_objects(&resource, namespace).await {
        Ok(Some(objects)) => Ok(zeabur_modules::Reading::Objects(objects)),
        Ok(None) => Ok(zeabur_modules::Reading::NotInstalled),
        Err(error) => Ok(zeabur_modules::Reading::Refused(
            error.into_unreadable(&resource.key())?.into(),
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
) -> Result<zeabur_modules::Reading<crate::views::UnreadableView>, ClusterError> {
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

/// The catalogue component that installs `module`.
pub(crate) fn component(
    catalogue: &[Component],
    module: &zeabur_modules::Module,
) -> Option<ComponentRef> {
    zeabur_catalog::component_ref(catalogue, module.component?)
}

/// The namespace Zeabur installs `module`'s component in, from the catalogue: the only namespace
/// its objects are read in. An install elsewhere is not Zeabur's and is not read.
///
/// # Errors
///
/// `Unavailable` when the catalogue is not read yet or names no namespace for the component.
pub(crate) fn namespace<'a>(
    catalogue: &'a [Component],
    module: &zeabur_modules::Module,
) -> Result<&'a str, ApiError> {
    module
        .component
        .and_then(|id| catalogue.iter().find(|c| c.id == id))
        .and_then(|c| c.namespace.as_deref())
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::Unavailable,
                format!(
                    "Zeabur has not read the catalog yet, so it does not know where {} is installed.",
                    module.id
                ),
            ))
        })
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
