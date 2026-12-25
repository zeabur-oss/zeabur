//! The requests to a service over time, from the metrics store.
//!
//! How many there were, how many failed and how fast they were answered: the queries are
//! `zeabur_modules::prometheus_api::requests`. The store is read the same way, by the same people,
//! as in [`crate::services::metrics`].

use axum::extract::{RawQuery, State};
use serde::Serialize;
#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::{Listed, WorkloadKind, id};
use zeabur_modules::prometheus_api::requests::{self, Point, Quantiles, Queries};
use zeabur_modules::prometheus_api::{PrometheusRange, QUERY, QUERY_RANGE, StoreError};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::projects::not_found;
use crate::services::metrics::{HistoryParams, HistorySource, HistoryVia, range, through_proxy};
use crate::services::store::{Missed, Source, fetch, read};
use crate::settings::metrics_store;

/// The requests Traefik sent to a service over a range. Connections from inside the cluster do
/// not pass Traefik and are not counted; neither are WebSocket connections.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRequests {
    /// `projects/{project}/services/{kind}/{name}/requests`.
    pub id: String,
    /// The store.
    pub source: HistorySource,
    /// The range.
    pub range: PrometheusRange,
    /// Seconds between two points.
    pub step: i64,
    /// The time of the range's last step: the range is `range` long and ends here.
    pub end: Timestamp,
    /// When requests were last counted in the project, whether or not there was one. Absent when
    /// they never were in the last 7 days: the Request metrics component is not installed. It may
    /// be after `end`, by less than a step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_counted: Option<Timestamp>,
    /// How fast the range's requests were answered.
    pub latency: RequestLatency,
    /// One point per step in which requests were counted, oldest first. A counted step without a
    /// request has a point with 0; one that was not counted has none. Not read: `404` when there
    /// is no store, a refusal, else that it did not answer; or why the project's Services, which
    /// tell whose requests they are, could not be read.
    pub points: Listed<RequestPoint>,
    /// The settings ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

/// The requests of one step.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestPoint {
    /// The end of the step.
    pub timestamp: Timestamp,
    /// All requests.
    pub requests: u64,
    /// Those answered with a 5xx.
    pub server_errors: u64,
    /// How fast they were answered.
    pub latency: RequestLatency,
}

/// The time to answer, in seconds, as quantiles; none without a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestLatency {
    /// Half of the requests took at most this long.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p50: Option<f64>,
    /// 95% of the requests took at most this long.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p95: Option<f64>,
}

impl From<Quantiles> for RequestLatency {
    fn from(Quantiles { p50, p95 }: Quantiles) -> Self {
        Self { p50, p95 }
    }
}

/// A number of requests; never negative.
const fn whole(value: f64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a number of requests is not negative and fits a u64"
    )]
    let whole = value.round().max(0.0) as u64;
    whole
}

fn point(point: &Point) -> Option<RequestPoint> {
    Some(RequestPoint {
        timestamp: Timestamp::from_second(point.at).ok()?,
        requests: whole(point.requests),
        server_errors: whole(point.server_errors),
        latency: point.latency.into(),
    })
}

pub(crate) fn unexpected(error: StoreError) -> Missed {
    Missed::Failed(Status::from_code(502, error.message))
}

/// The answer to `promql`, over `times` with `over` (their step) or at an instant.
#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
pub(crate) async fn ask(
    source: Source<'_>,
    promql: &str,
    times: &[i64],
    over: Option<i64>,
) -> Result<Value, Missed> {
    let (start, end) = (
        times.first().copied().unwrap_or_default(),
        times.last().copied().unwrap_or_default(),
    );
    let (path, encoded) = {
        let mut encoded = form_urlencoded::Serializer::new(String::new());
        encoded.append_pair("query", promql);
        let path = if let Some(step) = over {
            encoded
                .append_pair("start", &start.to_string())
                .append_pair("end", &end.to_string())
                .append_pair("step", &step.to_string());
            QUERY_RANGE
        } else {
            encoded.append_pair("time", &end.to_string());
            QUERY
        };
        (path, encoded.finish())
    };
    let body = fetch(source, path, &encoded).await?;
    serde_json::from_str(&body)
        .map_err(|error| Missed::Failed(Status::from_code(502, error.to_string())))
}

/// What the store knows of a service's requests.
#[derive(Default)]
struct Readings {
    last_counted: Option<i64>,
    points: Vec<Point>,
    latency: Quantiles,
}

/// Reads `queries`; only the first when nothing was ever counted. That one asks about `now`: the
/// range may end up to a step earlier, before the first minute was counted.
async fn read_all(
    source: Source<'_>,
    queries: &Queries,
    times: &[i64],
    step: i64,
    now: i64,
) -> Result<Readings, Missed> {
    let last_counted = ask(source, &queries.last_counted, &[now], None).await?;
    let Some(last_counted) = requests::last_counted(&last_counted).map_err(unexpected)? else {
        return Ok(Readings::default());
    };
    let (counted, answered, latency, range_latency) = futures_util::try_join!(
        ask(source, &queries.counted, times, Some(step)),
        ask(source, &queries.requests, times, Some(step)),
        ask(source, &queries.latency, times, Some(step)),
        ask(source, &queries.range_latency, times, None),
    )?;
    Ok(Readings {
        last_counted: Some(last_counted),
        points: requests::points(&counted, &answered, &latency, times).map_err(unexpected)?,
        latency: requests::quantiles(&range_latency).map_err(unexpected)?,
    })
}

/// The requests Traefik sent to a service over the last hour, 6 hours, day or week, as you: how
/// many, how many were answered with a 5xx, and how fast. They come from the Request metrics
/// component of Zeabur Catalog, about 2 minutes late. The requests are those to the Kubernetes
/// Services that select the workload, so two workloads behind one Service have the same. Who may
/// read them: see `GET /api/v1/projects/{project}/services/{kind}/{name}/metrics`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/requests",
    tag = "services", operation_id = "getServiceRequests",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("kind" = String, Path, description = "`deployment`, `statefulset`, `daemonset`, `job` or `cronjob` (any case)"),
           ("name" = String, Path),
           HistoryParams),
    responses((status = 200, body = ServiceRequests),
              Problems<400>, Problems<404>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path((project, kind, name)): Path<(String, String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ServiceRequests>, ApiError> {
    let range = range(raw.as_deref())?;
    let Some(workload_kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let document = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let service = document
        .document
        .project
        .services
        .iter()
        .find(|s| s.workload.kind == workload_kind && s.workload.name == name)
        .ok_or_else(|| not_found(&project, workload_kind.as_str(), &name))?;

    let store = metrics_store(cluster.as_ref(), &state.settings).await;
    let step = requests::step(range);
    let now = (state.clock)().as_second();
    let times = requests::times(range, now);
    let mut answer = ServiceRequests {
        id: format!("{}/requests", id::service(&project, workload_kind, &name)),
        source: HistorySource {
            service: store.service.to_string(),
            via: HistoryVia::ServiceProxy,
        },
        range,
        step,
        end: times
            .last()
            .and_then(|&t| Timestamp::from_second(t).ok())
            .unwrap_or_default(),
        last_counted: None,
        latency: RequestLatency::default(),
        points: Listed::Items(Vec::new()),
        errors: store.stored.errors.clone().into_iter().collect(),
    };
    if let Some(unread) = document.document.unread("services") {
        answer.points = Listed::Error(unread.clone());
        return Ok(Json(answer));
    }
    let queries = requests::queries(&project, &service.endpoint_names, range);
    let direct = Source::Store(store.read(cluster.as_ref(), state.store_http.as_ref()));
    let through_proxy = through_proxy(&state, handoff.as_ref(), store.source, &project);
    let (readings, proxied) = read(through_proxy, direct, |source| {
        Box::pin(read_all(source, &queries, &times, step, now))
    })
    .await;
    if proxied {
        answer.source.via = HistoryVia::ZeaburProxy;
    }
    answer.points = readings
        .map(|readings| {
            answer.last_counted = readings
                .last_counted
                .and_then(|at| Timestamp::from_second(at).ok());
            answer.latency = readings.latency.into();
            readings.points.iter().filter_map(point).collect()
        })
        .map_err(Status::from)
        .into();
    Ok(Json(answer))
}
