//! The nodes that take only builds, and the values of Zeabur Builder that send every build there
//! [build-nodes].
//!
//! Zeabur changes those values only of the Builder that the components page installed. One that
//! another tool installed keeps its settings there, so its nodes for builds stay as they are.
//!
//! [build-nodes]: https://github.com/zeabur-oss/builder/blob/main/docs/builds/build-nodes.mdx

use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog_engine::objects::{CHART_NAMESPACE, COMPONENT};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::helm_controller::helmcharts::HelmChart;
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::api::core::v1::{Node, Taint as NodeTaint};
use zeabur_kube::{Cluster, ClusterExt as _, ResourceRef};
use zeabur_plan::reservation::{
    has_builds_label, missing_build_label, selects_build_nodes, with_build_nodes,
};
use zeabur_plan::{FieldManager, Write};

use crate::cluster::components::{component_settings, helm_value};
use crate::cluster::github_app::NAMESPACE;
use crate::cluster::require_admin;
use crate::error::{ApiError, get_read, list_read, read_problem};
use crate::handlers::AppState;
use crate::writes::ClusterWrite;

/// The component that installs Zeabur Builder, and its chart release.
const BUILDER: &str = "zeabur-builder";
pub(in crate::cluster) const RELEASE: &str = "builder";

/// Who installed Zeabur Builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Installed {
    /// Nobody.
    No,
    /// The components page.
    Here,
    /// Another tool.
    Elsewhere,
}

impl Installed {
    pub(super) async fn read(cluster: &dyn Cluster) -> Result<Self, ApiError> {
        let chart = cluster
            .find::<HelmChart>(Some(CHART_NAMESPACE), RELEASE)
            .await
            .map_err(|e| {
                let read = get_read(
                    "helm.cattle.io",
                    "helmcharts",
                    Some(CHART_NAMESPACE),
                    RELEASE,
                );
                read_problem(e, "HelmChart builder", read)
            })?;
        if let Some(chart) = chart {
            let ours = (chart.metadata.labels.as_ref())
                .and_then(|labels| labels.get(COMPONENT))
                .is_some_and(|component| component == BUILDER);
            return Ok(if ours { Self::Here } else { Self::Elsewhere });
        }
        let controllers = cluster
            .list_labelled(
                &ResourceRef::of::<Deployment>(),
                Some(NAMESPACE),
                "app.kubernetes.io/name",
                BUILDER,
            )
            .await
            .map_err(|e| {
                let read = list_read("apps", "deployments", Some(NAMESPACE));
                read_problem(e, "the Deployments of Zeabur Builder", read)
            })?;
        Ok(if controllers.is_empty() {
            Self::No
        } else {
            Self::Elsewhere
        })
    }
}

/// The nodes for builds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildServers {
    /// The nodes that take builds, by name.
    pub servers: Vec<String>,
    /// Every build goes to one of `servers`, and waits while there is none.
    pub only: bool,
}

/// Zeabur Builder and its nodes.
pub(super) struct Builder {
    pub(super) installed: Installed,
    pub(super) servers: BuildServers,
    /// How many nodes the cluster has.
    pub(super) nodes: usize,
}

impl Builder {
    /// A person who may not read Zeabur Builder may not change it either.
    pub(super) async fn read(cluster: &dyn Cluster) -> Result<Self, ApiError> {
        match Self::found(cluster).await {
            Err(error) if error.0.kind == Kind::Forbidden => Ok(Self::elsewhere()),
            found => found,
        }
    }

    fn elsewhere() -> Self {
        Self {
            installed: Installed::Elsewhere,
            servers: BuildServers::default(),
            nodes: 0,
        }
    }

    async fn found(cluster: &dyn Cluster) -> Result<Self, ApiError> {
        let installed = Installed::read(cluster).await?;
        if installed == Installed::Elsewhere {
            return Ok(Self::elsewhere());
        }
        let nodes = cluster
            .list::<Node>(None)
            .await
            .map_err(|e| read_problem(e, "the cluster's nodes", list_read("", "nodes", None)))?;
        let only = installed == Installed::Here
            && selects_build_nodes(
                helm_value(cluster, RELEASE, "builds.nodeSelector")
                    .await?
                    .as_ref(),
            );
        let mut servers: Vec<String> = nodes
            .iter()
            .filter(|n| has_builds_label(n.metadata.labels.as_ref()))
            .filter_map(|n| n.metadata.name.clone())
            .collect();
        servers.sort();
        Ok(Self {
            installed,
            servers: BuildServers { servers, only },
            nodes: nodes.len(),
        })
    }

    /// What a person can choose for a node, which is `for_builds` now or not: nothing on a cluster
    /// with one node, unless there is something to undo.
    pub(super) fn offered(self, for_builds: bool) -> Option<BuildServers> {
        let offers = match self.installed {
            Installed::Here => self.nodes > 1 || for_builds || self.servers.only,
            Installed::No => for_builds,
            Installed::Elsewhere => false,
        };
        offers.then_some(self.servers)
    }

    /// Whether every build would wait without `node`.
    pub(super) fn waits_without(&self, node: &str) -> bool {
        self.servers.only && self.servers.servers.iter().all(|name| name == node)
    }
}

/// Refuses a node whose `labels` lack one that someone set for builds: no build would start there.
pub(super) async fn check_labels(
    cluster: &dyn Cluster,
    labels: Option<&BTreeMap<String, String>>,
) -> Result<(), ApiError> {
    let selector = helm_value(cluster, RELEASE, "builds.nodeSelector").await?;
    let Some(label) = missing_build_label(selector.as_ref(), labels) else {
        return Ok(());
    };
    Err(ApiError::from(Problem::new(
        Kind::BadRequest,
        format!(
            "Zeabur Builder runs builds only on nodes with the label {label}, which this node \
             does not have. Add the label to the node, or change builds.nodeSelector of Zeabur \
             Builder under Cluster components."
        ),
    )))
}

/// The write that sends every build to the nodes for builds, one of which has the taints `node`, or
/// no longer without it; `None` when the settings of Zeabur Builder say so already.
pub(super) async fn settings_write(
    state: &AppState,
    cluster: &dyn Cluster,
    node: Option<&[NodeTaint]>,
) -> Result<Option<ClusterWrite>, ApiError> {
    component_settings(state, cluster, BUILDER, RELEASE, |values| {
        Ok(with_build_nodes(values, node)?)
    })
    .await
}

/// Whether `write` is one that [`settings_write`] makes of the settings.
pub(in crate::cluster) const fn is_settings(write: &ClusterWrite) -> bool {
    matches!(
        write.write,
        Write::Create {
            field_manager: Some(FieldManager::Settings),
            ..
        } | Write::Apply {
            field_manager: FieldManager::Settings,
            ..
        }
    )
}

/// Refuses `writes` that change the settings of a chart, for anyone but an administrator.
pub(in crate::cluster) async fn check_settings(
    cluster: &dyn Cluster,
    writes: &[ClusterWrite],
) -> Result<(), ApiError> {
    if !(writes.iter()).any(|w| w.target.resource.is("helm.cattle.io", "helmchartconfigs")) {
        return Ok(());
    }
    require_admin(cluster, "a node for builds", "it changes Zeabur Builder.").await
}
