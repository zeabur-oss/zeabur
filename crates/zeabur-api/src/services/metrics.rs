//! What a service used over time: CPU, memory and restarts of its pods, from the metrics store
//! (see `zeabur_modules::prometheus_api` for the queries, `crate::settings` for the store).
//!
//! # Who can see it
//!
//! The store has no notion of projects: whoever may reach it may ask it anything, about every
//! namespace. So it is read one of two ways.
//!
//! - Through Zeabur Proxy (`crates/zeabur-proxy`), when Zeabur has one and the store in use is the
//!   default one, the store the proxy reads. Zeabur hands it the person's token; the proxy asks
//!   kube-apiserver whether they may `get` `metrics.proxy.zeabur.com` in the project's namespace
//!   and holds every query to that namespace (VictoriaMetrics' `extra_label`). Viewers, developers
//!   and anyone with Kubernetes' `view` have that right (the chart's
//!   `zeabur-proxy-metrics-reader`), the same people who may read the pods' current usage.
//! - Otherwise, through kube-apiserver's service proxy as the person, so the right that decides is
//!   `get` on `services/proxy` for the store's Service. kube-apiserver does not tell the store who
//!   is asking (it removes `Authorization` and the impersonation headers before proxying)
//!   [k8s-authn-filter], so being allowed this is being allowed every project's metrics, and only
//!   people who may see the whole cluster should be. Kubernetes' `edit` and `admin` roles include
//!   `services/proxy` only in their own namespace, and `view` not at all [k8s-bootstrap-policy], so
//!   a tenant does not get it unless someone grants it.
//!
//! [k8s-authn-filter]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/filters/authentication.go
//! [k8s-bootstrap-policy]: https://github.com/kubernetes/kubernetes/blob/master/plugin/pkg/auth/authorizer/rbac/bootstrappolicy/policy.go

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use serde::Serialize;
#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::ResourceList;
use zeabur_modules::prometheus_api::{
    self, PrometheusRange, PrometheusRestart, PrometheusSeries, QUERY_RANGE, Query,
};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::services::store::{METRICS, Missed, Source, fetch, read};
use crate::settings::{SettingSource, StoreState, metrics_store};

/// The store a history came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HistorySource {
    /// Its Service port, `namespace/name:port`.
    pub service: String,
    /// How it was read, which decides who may read it.
    pub via: HistoryVia,
}

/// How the store was read. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryVia {
    /// Through Zeabur Proxy, held to the project's namespace: project members may read it.
    ZeaburProxy,
    /// Through kube-apiserver's service proxy: whoever may read it may read every project's
    /// metrics.
    ServiceProxy,
}

/// A service's CPU, memory and restarts over a range, one sample per pod and time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceMetrics {
    /// `projects/{project}/services/{kind}/{name}/metrics`.
    pub id: String,
    /// Whether the store answered.
    pub state: StoreState,
    /// The store.
    pub source: HistorySource,
    /// The range.
    pub range: PrometheusRange,
    /// Seconds between two samples of a pod.
    pub step: i64,
    /// The time of the range's last step: the range is `range` long and ends here.
    pub end: Timestamp,
    /// The samples, as metrics.k8s.io `PodMetrics` items, by pod and then time: every pod the
    /// store knows in the range, also those replaced since. A time without a sample has no item.
    pub items: Vec<PodSample>,
    /// Restarts, oldest first; absent when the store has no restart counts (it does not scrape
    /// kube-state-metrics), which is not the same as none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restarts: Option<Vec<PrometheusRestart>>,
    /// kube-apiserver's or the store's words when it did not answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The settings ConfigMap or the store, when the person may not read it.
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
fn range(raw: Option<&str>) -> Result<PrometheusRange, ApiError> {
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

/// One range query; the values, or why there are none.
#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
async fn query(
    source: Source<'_>,
    query: &Query,
    range: PrometheusRange,
    times: &[i64],
) -> Result<Vec<PrometheusSeries>, Missed> {
    let (Some(&start), Some(&end)) = (times.first(), times.last()) else {
        return Ok(Vec::new());
    };
    let encoded = form_urlencoded::Serializer::new(String::new())
        .append_pair("query", &query.promql)
        .append_pair("start", &start.to_string())
        .append_pair("end", &end.to_string())
        .append_pair("step", &range.step().to_string())
        .finish();
    let body = fetch(source, QUERY_RANGE, &encoded).await?;
    let answer: Value = serde_json::from_str(&body)
        .map_err(|error| Missed::Failed(StoreState::Unavailable, None, error.to_string()))?;
    prometheus_api::series(&answer, times, query.scale)
        .map_err(|error| Missed::Failed(StoreState::Unavailable, None, error.message))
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

/// CPU, memory and restarts (`None` when the store keeps no restart counts).
type Readings = (
    Vec<PrometheusSeries>,
    Vec<PrometheusSeries>,
    Option<Vec<PrometheusRestart>>,
);

async fn read_all(
    source: Source<'_>,
    queries: &prometheus_api::Queries,
    range: PrometheusRange,
    times: &[i64],
) -> Result<Readings, Missed> {
    let (cpu, memory, restarts) = futures_util::join!(
        query(source, &queries.cpu, range, times),
        query(source, &queries.memory, range, times),
        query(source, &queries.restarts, range, times),
    );
    let (cpu, memory) = (cpu?, memory?);
    // No restart counts at all: the store has no kube-state-metrics, so restarts are unknown.
    let restarts = match restarts {
        Ok(counts) if !counts.is_empty() => {
            let oom_killed = if counts
                .iter()
                .flat_map(|s| &s.values)
                .flatten()
                .any(|&v| v >= 0.5)
            {
                query(source, &queries.oom_killed, range, times)
                    .await
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            Some(prometheus_api::restarts(&counts, &oom_killed, times))
        }
        Ok(_) | Err(_) => None,
    };
    Ok((cpu, memory, restarts))
}

/// What a service's pods used over the last hour, 6 hours, day or week, from the metrics store,
/// as you: CPU (nanocores) and memory (the working set, bytes) per pod, and restarts when the
/// store has kube-state-metrics. Pods are the service's by name, so those a rollout replaced
/// are included. Always `200` once the parameters are valid: `state` says when there is no
/// store, you may not read it (`unreadable` names the right), or it did not answer. With Zeabur
/// Proxy and the default store, the right is `get` on `metrics.proxy.zeabur.com` in the project,
/// which project members have; otherwise it is `get` on the store's `services/proxy`, which is
/// reading every project's metrics: see the description of `GET /api/v1/settings/metrics-store`.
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
    Credential(handoff): Credential,
    Path((project, kind, name)): Path<(String, String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ServiceMetrics>, ApiError> {
    let range = range(raw.as_deref())?;
    if !zeabur_core::dns::is_dns_label(&project) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{project:?} is not a project's name."),
        )));
    }
    let pods = prometheus_api::pod_pattern(&kind, &name).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::BadRequest,
            format!(
                "History is kept for Deployments, StatefulSets, DaemonSets, Jobs and CronJobs \
                 with a Kubernetes name, not {kind} {name:?}."
            ),
        ))
    })?;
    let store = metrics_store(cluster.as_ref(), &state.settings).await;
    let times = range.times((state.clock)().as_second());
    let queries = prometheus_api::queries(&project, &pods, range);
    let end = times
        .last()
        .and_then(|&t| Timestamp::from_second(t).ok())
        .unwrap_or_default();
    let mut metrics = ServiceMetrics {
        id: format!(
            "projects/{project}/services/{}/{name}/metrics",
            kind.to_ascii_lowercase()
        ),
        state: StoreState::Available,
        source: HistorySource {
            service: store.service.to_string(),
            via: HistoryVia::ServiceProxy,
        },
        range,
        step: range.step(),
        end,
        items: Vec::new(),
        restarts: None,
        message: None,
        errors: store.stored.errors.clone().into_iter().collect(),
    };
    let direct = Source::Store(store.read(cluster.as_ref(), state.store_http.as_ref()));
    let through_proxy = match (&state.zeabur_proxy, &handoff, store.source) {
        (Some(proxy), Some(handoff), SettingSource::Default) => Some(Source::Proxy(
            proxy.as_ref(),
            &handoff.token,
            project.as_str(),
            METRICS,
        )),
        _ => None,
    };
    let (readings, proxied) = read(through_proxy, direct, |source| {
        Box::pin(read_all(source, &queries, range, &times))
    })
    .await;
    if proxied {
        metrics.source.via = HistoryVia::ZeaburProxy;
    }
    let (cpu, memory, restarts) = match readings {
        Ok(readings) => readings,
        Err(missed) => {
            let (state, refusal, message) = missed.into_failure();
            metrics.state = state;
            metrics.message = Some(message);
            metrics.errors.extend(refusal);
            return Ok(Json(metrics));
        }
    };
    metrics.restarts = restarts;
    metrics.items = samples(&cpu, &memory, &times, queries.cpu_window);
    Ok(Json(metrics))
}
