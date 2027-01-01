//! What each namespace's pods use now, for the projects page: one read of metrics-server's
//! `PodMetrics` and one of the nodes, whatever the number of projects.
//!
//! `cluster::usage` also says what the pods reserve, and lists every pod of the cluster for it.
//! This does not, so it costs a fraction of that read.
//!
//! A person who may not list `pods.metrics.k8s.io` in all namespaces gets the projects they may
//! read, one small LIST for each and a few at a time.

use std::collections::BTreeMap;

use futures_util::{StreamExt as _, TryStreamExt as _, future};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::Status;
use zeabur_core::quantity;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Node};
use zeabur_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::Listed;
use zeabur_modules::metrics_server::{POD_METRICS, PodUsage, pod_usage};

use super::modules;
use crate::error::Problems;
use crate::extract::Json;
use crate::handlers::Person;

/// How many projects are read at the same time.
const CONCURRENCY: usize = 8;

/// CPU and memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    /// CPU, in millicores.
    pub cpu_millicores: u64,
    /// Memory, in bytes.
    pub memory_bytes: u64,
}

impl Resources {
    fn add(&mut self, cpu: Option<&str>, memory: Option<&str>) {
        let read =
            |text: Option<&str>, parse: fn(&str) -> Option<u64>| text.and_then(parse).unwrap_or(0);
        self.cpu_millicores = self
            .cpu_millicores
            .saturating_add(read(cpu, quantity::millicores));
        self.memory_bytes = self
            .memory_bytes
            .saturating_add(read(memory, quantity::bytes));
    }
}

/// What the pods of one namespace use now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamespaceUse {
    /// The namespace.
    pub namespace: String,
    /// What its pods use: CPU over metrics-server's window, and the working set.
    #[serde(flatten)]
    pub used: Resources,
}

/// What each namespace uses now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsUsage {
    /// `cluster/project-usage`.
    pub id: String,
    /// Each namespace with a sample, by name. One missing here has none: unknown, not zero. Not
    /// read: `404` when metrics-server is not installed, a refusal, else that it did not answer.
    pub namespaces: Listed<NamespaceUse>,
    /// What use is measured against, as on the cluster page: the CPU the nodes have for pods, and
    /// their whole memory. Absent when the nodes were not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<Resources>,
}

/// What the pods of each namespace use now, and what the nodes have.
///
/// Approximate ("meant only for autoscaling purposes"). A person who may not read every namespace
/// gets the projects they may read. Always `200`: `namespaces` says why metrics-server was not
/// read.
#[utoipa::path(get, path = "/api/v1/cluster/project-usage", tag = "cluster",
    operation_id = "getProjectsUsage",
    responses((status = 200, body = ProjectsUsage), Problems<401>))]
pub(crate) async fn get(Person(cluster): Person) -> Json<ProjectsUsage> {
    let cluster = cluster.as_ref();
    let (samples, nodes) = futures_util::join!(samples(cluster), cluster.list::<Node>(None));
    Json(ProjectsUsage {
        id: "cluster/project-usage".to_owned(),
        namespaces: samples.map(sum).into(),
        total: nodes.ok().map(|nodes| total(&nodes)),
    })
}

/// Every pod's sample, or those of the projects the person may read.
async fn samples(cluster: &dyn Cluster) -> Result<Vec<PodUsage>, Status> {
    match read(cluster, None).await {
        Err(refused) if refused.code == 403 => in_projects(cluster, refused).await,
        answer => answer,
    }
}

async fn read(cluster: &dyn Cluster, namespace: Option<&str>) -> Result<Vec<PodUsage>, Status> {
    let read = modules::read_metrics(cluster, &POD_METRICS, namespace).await;
    modules::measured(read, |objects| {
        Ok(pod_usage(&zeabur_modules::try_parsed_all(objects)?))
    })
}

/// The samples of each project the person may read; `refused` when they may read none.
///
/// # Errors
///
/// Also at the first project that metrics-server does not answer for: it does not answer for the
/// others either, and each would wait for its own deadline.
async fn in_projects(cluster: &dyn Cluster, refused: Status) -> Result<Vec<PodUsage>, Status> {
    let namespaces = cluster.list::<Namespace>(None).await.unwrap_or_default();
    let names: Vec<String> = namespaces
        .into_iter()
        .filter(|n| {
            let labels = n.metadata.labels.as_ref();
            labels.is_some_and(|l| l.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name)
        .collect();
    let allowed: Vec<Vec<PodUsage>> = futures_util::stream::iter(names)
        .map(|name| async move {
            match read(cluster, Some(&name)).await {
                Err(refused) if refused.code == 403 => Ok(None),
                answer => answer.map(Some),
            }
        })
        .buffer_unordered(CONCURRENCY)
        .try_filter_map(future::ok)
        .try_collect()
        .await?;
    if allowed.is_empty() {
        return Err(refused);
    }
    Ok(allowed.into_iter().flatten().collect())
}

fn sum(samples: Vec<PodUsage>) -> Vec<NamespaceUse> {
    let mut sums: BTreeMap<String, Resources> = BTreeMap::new();
    for sample in samples {
        let used = sums.entry(sample.namespace).or_default();
        for container in &sample.containers {
            used.add(Some(&container.cpu), Some(&container.memory));
        }
    }
    sums.into_iter()
        .map(|(namespace, used)| NamespaceUse { namespace, used })
        .collect()
}

fn total(nodes: &[Node]) -> Resources {
    let mut total = Resources::default();
    for status in nodes.iter().filter_map(|node| node.status.as_ref()) {
        let amount = |list: Option<&BTreeMap<String, Quantity>>, name: &str| {
            Some(list?.get(name)?.0.clone())
        };
        let cpu = amount(
            status.allocatable.as_ref().or(status.capacity.as_ref()),
            "cpu",
        );
        let memory = amount(status.capacity.as_ref(), "memory");
        total.add(cpu.as_deref(), memory.as_deref());
    }
    total
}
