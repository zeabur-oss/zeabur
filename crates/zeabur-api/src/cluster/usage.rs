//! What each namespace's pods reserve, may use at most and use now, summed from one cluster-wide
//! read of pods and one of metrics-server's `PodMetrics`.
//!
//! Requests and limits follow `capacity::pod_amounts`, as the nodes do. A pod without a limit adds
//! nothing to the namespace's limit; `unlimited` counts those pods, so a client can tell a low
//! limit from a missing one. Usage is approximate, "meant only for autoscaling purposes"
//! [metrics-server], and leaves out pods that metrics-server has no sample for yet (see
//! `zeabur_modules::metrics_server`).
//!
//! The person needs `list` on `pods` in all namespaces; a refusal is this endpoint's `403`.
//! `list` on `pods.metrics.k8s.io` adds usage, and `list` on `namespaces` tells projects apart.
//! A refusal of either leaves that part out and names it in `unreadable`.
//!
//! [metrics-server]: https://github.com/kubernetes-sigs/metrics-server

use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_PROJECT, never_a_project};
use zeabur_core::problem::Status;
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_model::{ObjectReference, ProjectDetails, ResourceList};

use super::capacity::{self, Amount};
use super::{WIDE_LIMIT, modules, optional, refused};
use crate::error::{ApiError, Problems, list_read};
use crate::extract::Json;
use crate::handlers::Person;
use crate::views::PodScan;

/// How many pods set no limit, for each resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Unlimited {
    /// Pods without a CPU limit.
    pub cpu: u64,
    /// Pods without a memory limit.
    pub memory: u64,
}

/// One namespace's pods together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamespaceUsage {
    /// Its Namespace.
    pub origin: ObjectReference,
    /// The namespace.
    pub namespace: String,
    /// A project: the Namespace has the label `zeabur.com/project`. Absent when namespaces
    /// cannot be listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adopted: Option<bool>,
    /// A namespace Kubernetes (`kube-` prefix) or Zeabur keeps for itself.
    pub system: bool,
    /// A project's display name, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Its unfinished pods that were read.
    pub pods: u64,
    /// What those pods reserve.
    pub requests: ResourceList,
    /// What those pods may use at most; a pod without a limit adds nothing.
    pub limits: ResourceList,
    /// Pods that set no limit.
    pub unlimited: Unlimited,
    /// What its pods use now, with `pods` the number measured; absent unless `metrics` is
    /// `available`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ResourceList>,
}

/// Every namespace together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    /// Reserved.
    pub requests: ResourceList,
    /// Limits.
    pub limits: ResourceList,
    /// In use; absent unless `metrics` is `available`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<ResourceList>,
}

/// What each namespace reserves and uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterUsage {
    /// `cluster/usage`.
    pub id: String,
    /// Each namespace with a pod or a sample, by name.
    pub items: Vec<NamespaceUsage>,
    /// Every namespace together.
    pub totals: UsageTotals,
    /// `complete`, or `partial` when the read stopped at 5,000 pods.
    pub pod_scan: PodScan,
    /// How many unfinished pods were read.
    pub pods_scanned: usize,
    /// Why nothing has `usage`, when metrics-server was not read: `404` when it is not installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_error: Option<Status>,
    /// The window CPU is averaged over, as metrics-server writes it (`15s`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// What else could not be read.
    pub errors: Vec<Status>,
}

#[derive(Default)]
struct Sum {
    pods: u64,
    requests: Amount,
    limits: Amount,
    unlimited: Unlimited,
    usage: Amount,
    sampled: u64,
}

fn resources(amount: Amount, pods: Option<u64>) -> ResourceList {
    let list = ResourceList::amounts(amount.cpu, amount.memory);
    match pods {
        Some(pods) => list.with_pods(pods),
        None => list,
    }
}

/// Adds each sample to its namespace; returns the newest sample's window.
fn add_usage(
    samples: Vec<zeabur_modules::metrics_server::PodUsage>,
    sums: &mut BTreeMap<String, Sum>,
) -> Option<String> {
    let window = samples
        .iter()
        .max_by(|a, b| a.sampled_at.cmp(&b.sampled_at))
        .and_then(|newest| newest.window.clone());
    for sample in samples {
        let sum = sums.entry(sample.namespace).or_default();
        for container in &sample.containers {
            sum.usage.add(Amount {
                cpu: capacity::millicores(&container.cpu).unwrap_or(0),
                memory: capacity::bytes(&container.memory).unwrap_or(0),
            });
        }
        sum.sampled += 1;
    }
    window
}

/// Each project's name, with its display name.
fn projects_of(list: Vec<Namespace>) -> BTreeMap<String, Option<String>> {
    list.into_iter()
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|l| l.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| {
            let details = ProjectDetails::from_annotations(n.metadata.annotations.as_ref());
            Some((n.metadata.name?, details.display_name))
        })
        .collect()
}

/// What each namespace's pods reserve, may use at most and use now.
///
/// Requests and limits are summed from every unfinished pod, as for the nodes; a pod without a
/// limit adds nothing and is counted in `unlimited`. Usage comes from metrics-server and is
/// approximate. `403` when pods cannot be listed in all namespaces. Without metrics-server, or
/// without the right to read it, `metrics` says so and usage is absent. Without `list` on
/// namespaces, `adopted` is absent.
#[utoipa::path(get, path = "/api/v1/cluster/usage", tag = "cluster", operation_id = "getClusterUsage",
    responses((status = 200, body = ClusterUsage), Problems<403>))]
pub(crate) async fn get(Person(cluster): Person) -> Result<Json<ClusterUsage>, ApiError> {
    let (pods, metrics, namespaces) = futures_util::join!(
        cluster.cluster_pods(WIDE_LIMIT),
        modules::read_metrics(
            cluster.as_ref(),
            &zeabur_modules::metrics_server::POD_METRICS,
            None
        ),
        cluster.list::<Namespace>(None)
    );
    let pods = pods.map_err(|e| {
        refused(
            e,
            "the cluster's pods",
            "`list` on `pods` (all namespaces)",
            list_read("", "pods", None),
        )
    })?;
    let mut unreadable = Vec::new();
    // A project's name, and its display name.
    let projects: Option<BTreeMap<String, Option<String>>> = optional(
        namespaces,
        list_read("", "namespaces", None),
        &mut unreadable,
    )
    .map_err(|e| ApiError::from(e.into_problem("the cluster's namespaces")))?
    .map(projects_of);

    let mut sums: BTreeMap<String, Sum> = BTreeMap::new();
    for pod in &pods.pods {
        let (requests, limits) = capacity::pod_amounts(pod);
        let sum = sums.entry(pod.namespace.clone()).or_default();
        sum.pods += 1;
        sum.requests.add(requests);
        sum.limits.add(limits);
        sum.unlimited.cpu += u64::from(limits.cpu == 0);
        sum.unlimited.memory += u64::from(limits.memory == 0);
    }

    let usage = modules::measured(metrics, |objects| {
        Ok(zeabur_modules::metrics_server::pod_usage(
            &zeabur_modules::try_parsed_all(objects)?,
        ))
    })
    .map(|samples| add_usage(samples, &mut sums));
    let measured = usage.is_ok();
    let (window, usage_error) = match usage {
        Ok(window) => (window, None),
        Err(error) => (None, Some(error)),
    };

    let mut totals = Sum::default();
    let items: Vec<NamespaceUsage> = sums
        .into_iter()
        .map(|(namespace, sum)| {
            totals.requests.add(sum.requests);
            totals.limits.add(sum.limits);
            totals.usage.add(sum.usage);
            totals.sampled += sum.sampled;
            NamespaceUsage {
                origin: ObjectReference::complete("v1", "Namespace", None, &namespace),
                adopted: projects.as_ref().map(|p| p.contains_key(&namespace)),
                system: never_a_project(&namespace),
                display_name: projects
                    .as_ref()
                    .and_then(|p| p.get(&namespace).cloned().flatten()),
                pods: sum.pods,
                requests: resources(sum.requests, None),
                limits: resources(sum.limits, None),
                unlimited: sum.unlimited,
                usage: measured.then(|| resources(sum.usage, Some(sum.sampled))),
                namespace,
            }
        })
        .collect();
    Ok(Json(ClusterUsage {
        id: "cluster/usage".to_owned(),
        items,
        totals: UsageTotals {
            requests: resources(totals.requests, None),
            limits: resources(totals.limits, None),
            usage: measured.then(|| resources(totals.usage, Some(totals.sampled))),
        },
        pod_scan: PodScan::of(Some(&pods)),
        pods_scanned: pods.pods.len(),
        usage_error,
        window,
        errors: unreadable,
    }))
}
