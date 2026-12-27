//! What a service used over time: CPU, memory and restarts of its pods, from the metrics store
//! (see `zeabur_modules::prometheus_api` for the queries, `crate::settings` for the store).
//!
//! See `crate::history` for access checks.

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::{Listed, ResourceList};
use zeabur_modules::prometheus_api::{
    self, Namespace, PrometheusRange, PrometheusRestart, PrometheusSeries,
};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
pub use crate::history::{HistorySource, HistoryVia};

/// A service's CPU, memory and restarts over a range, one sample per pod and time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceMetrics {
    /// `projects/{project}/services/{kind}/{name}/metrics`.
    pub id: String,
    /// The store.
    pub source: HistorySource,
    /// Why this read returned no history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_unavailable: Option<crate::history::HistoryUnavailable>,
    /// The range.
    pub range: PrometheusRange,
    /// Seconds between two samples of a pod.
    pub step: i64,
    /// The time of the range's last step: the range is `range` long and ends here.
    pub end: Timestamp,
    /// The samples, as metrics.k8s.io `PodMetrics` items, by pod and then time: every pod the
    /// store knows in the range, also those replaced since. A time without a sample has no item.
    /// Not read: `404` when there is no store, a refusal, else that it did not answer.
    pub samples: Listed<PodSample>,
    /// Restarts, oldest first; absent when the store has no restart counts (it does not scrape
    /// kube-state-metrics), which is not the same as none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restarts: Option<Vec<PrometheusRestart>>,
    /// The settings ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

/// What one pod used in one step, as a metrics.k8s.io `PodMetrics` item has it [pod-metrics].
///
/// [pod-metrics]: https://github.com/kubernetes/metrics/blob/master/pkg/apis/metrics/v1beta1/types.go
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PodSample {
    /// The pod.
    pub metadata: SampleMetadata,
    /// The end of the window the sample covers.
    pub timestamp: Timestamp,
    /// How long CPU is averaged over, as `120s`.
    pub window: String,
    /// `cpu` (in nanocores, as `1500000n`) and `memory` (the working set's highest in the step,
    /// in bytes), each left out when the store has no value.
    pub usage: ResourceList,
}

/// The name of the pod a sample is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SampleMetadata {
    /// The pod's name.
    pub name: String,
}

/// The parameters of a history (for the description; parsed by hand).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct HistoryParams {
    /// `1h` (the default, a point every 15 s), `6h` (1 min), `24h` (5 min) or `7d` (30 min).
    range: Option<String>,
}

/// The `range` of a query string; `1h` when it names none.
pub(super) fn range(raw: Option<&str>) -> Result<PrometheusRange, ApiError> {
    match form_urlencoded::parse(raw.unwrap_or_default().as_bytes()).find(|(key, _)| key == "range")
    {
        None => Ok(PrometheusRange::default()),
        Some((_, text)) => PrometheusRange::parse(&text).ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                format!("`range` must be `1h`, `6h`, `24h` or `7d`, not {text:?}."),
            ))
        }),
    }
}

/// A value as a whole number for a quantity; values are never negative.
const fn whole(value: f64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "nanocores and bytes are not negative and fit a u64"
    )]
    let whole = value.round().max(0.0) as u64;
    whole
}

/// One pod's values of one query, when the store has the pod.
type Values<'a> = Option<&'a [Option<f64>]>;

/// The samples of `cpu` (nanocores) and `memory` (bytes) on `times`, by pod and then time.
fn samples(
    cpu: &[PrometheusSeries],
    memory: &[PrometheusSeries],
    times: &[i64],
    window: i64,
) -> Vec<PodSample> {
    let mut pods: BTreeMap<&str, (Values<'_>, Values<'_>)> = BTreeMap::new();
    for series in cpu {
        pods.entry(&series.pod).or_default().0 = Some(&series.values);
    }
    for series in memory {
        pods.entry(&series.pod).or_default().1 = Some(&series.values);
    }
    let at = |values: Values<'_>, i: usize| values.and_then(|v| v.get(i).copied().flatten());
    pods.into_iter()
        .flat_map(|(pod, (cpu, memory))| {
            times.iter().enumerate().filter_map(move |(i, &time)| {
                let usage = ResourceList::written(
                    at(cpu, i).map(|v| format!("{}n", whole(v))),
                    at(memory, i).map(|v| whole(v).to_string()),
                );
                if usage.is_empty() {
                    return None;
                }
                Some(PodSample {
                    metadata: SampleMetadata {
                        name: pod.to_owned(),
                    },
                    timestamp: Timestamp::from_second(time).ok()?,
                    window: format!("{window}s"),
                    usage,
                })
            })
        })
        .collect()
}

/// What a service's pods used over the last hour, 6 hours, day or week, from the metrics store,
/// as you: CPU (nanocores) and memory (the working set, bytes) per pod, and restarts when the
/// store has kube-state-metrics. Pods are the service's by name, so those a rollout replaced
/// are included. The default store accepts `get metrics.proxy.zeabur.com` in the project
/// when project history is on. The other way to read is `get services/proxy` on the store.
/// `historyUnavailable` says why there are no samples.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/metrics",
    tag = "services", operation_id = "getServiceMetrics",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("kind" = String, Path, description = "`deployment`, `statefulset`, `daemonset`, `job` or `cronjob` (any case)"),
           ("name" = String, Path),
           HistoryParams),
    responses((status = 200, body = ServiceMetrics),
              Problems<400>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ServiceMetrics>, ApiError> {
    let range = range(raw.as_deref())?;
    let namespace = Namespace::parse(&project).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{project:?} is not a project's name."),
        ))
    })?;
    let pods = prometheus_api::pod_pattern(&kind, &name).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::BadRequest,
            format!(
                "History is kept for Deployments, StatefulSets, DaemonSets, Jobs and CronJobs \
                 with a Kubernetes name, not {kind} {name:?}."
            ),
        ))
    })?;
    let times = range.times((state.clock)().as_second());
    let page = state
        .history
        .read(
            cluster.as_ref(),
            &namespace,
            crate::history::Usage {
                pods,
                range,
                times: &times,
            },
        )
        .await;
    let end = times
        .last()
        .and_then(|&t| Timestamp::from_second(t).ok())
        .unwrap_or_default();
    let mut metrics = ServiceMetrics {
        id: format!(
            "projects/{project}/services/{}/{name}/metrics",
            kind.to_ascii_lowercase()
        ),
        source: page.source,
        history_unavailable: page.unavailable,
        range,
        step: range.step(),
        end,
        samples: Listed::Items(Vec::new()),
        restarts: None,
        errors: page.errors,
    };
    metrics.samples = page
        .answer
        .map(|(cpu, memory, restarts, window)| {
            metrics.restarts = restarts;
            samples(&cpu, &memory, &times, window)
        })
        .into();
    metrics.history_unavailable =
        crate::history::HistoryUnavailable::listed(page.unavailable, &metrics.samples);
    Ok(Json(metrics))
}
