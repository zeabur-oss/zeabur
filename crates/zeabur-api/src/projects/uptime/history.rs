//! What a domain did over time: its outages and how fast it answered (see
//! `zeabur_modules::blackbox_exporter::history`).

use axum::extract::{RawQuery, State};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::blackbox_exporter::history::{
    Outage, OutageReason, Spans, Unchecked, reason, spans,
};
use zeabur_modules::prometheus_api::PrometheusRange;

use super::{named, refused, targets};
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::history::{OverTime, Timeline};

/// What the checks of a URL measured over a range.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeHistory {
    /// `projects/{project}/uptime/history`.
    pub id: String,
    /// The URL.
    pub url: String,
    /// Why the lists are empty: `404` when there is no metrics store, a refusal, else that it did
    /// not answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics_error: Option<Status>,
    /// Why this read returned no history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_unavailable: Option<crate::history::HistoryUnavailable>,
    /// Seconds between two of `responses`.
    pub step: i64,
    /// One for each step of the range, oldest first.
    pub responses: Vec<UptimeResponse>,
    /// The outages in the range, newest first. One that began before the range has its own start.
    pub outages: Vec<UptimeOutage>,
    /// The times in the range in which no check ran, newest first; not the time before the first
    /// check.
    pub unchecked: Vec<UptimeUnchecked>,
}

/// How fast a URL answered in one step.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeResponse {
    /// The end of the step.
    pub timestamp: Timestamp,
    /// The average seconds of the checks that got a 2xx; absent when none did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

/// A time in which every check failed. A single failed check makes one of a minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeOutage {
    /// When a check first failed; absent when that was more than 7 days ago.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Timestamp>,
    /// When a check got a 2xx again, or the checks stopped; absent while it lasts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<Timestamp>,
    /// Why its last check failed; absent when the check does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<OutageReason>,
}

/// A time in which no check ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeUnchecked {
    /// Its start.
    pub start: Timestamp,
    /// Its end.
    pub end: Timestamp,
}

/// The parameters (for the description; parsed by hand).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct UptimeHistoryParams {
    /// The address of a domain, such as `https://shop.example.com`, without a path.
    url: String,
    /// `24h` (the default, a response every 5 min) or `7d` (30 min).
    range: Option<String>,
}

/// The URL and the range of a query string.
fn asked(raw: Option<&str>) -> Result<(String, PrometheusRange), ApiError> {
    let Ok([(url, _)]) = <[_; 1]>::try_from(targets(raw)?) else {
        return Err(refused("Ask for one `url`.".to_owned()));
    };
    let range = form_urlencoded::parse(raw.unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "range")
        .map_or(Ok(PrometheusRange::Day), |(_, text)| {
            PrometheusRange::parse(&text)
                .filter(|range| matches!(range, PrometheusRange::Day | PrometheusRange::Week))
                .ok_or_else(|| refused(format!("`range` must be `24h` or `7d`, not {text:?}.")))
        })?;
    Ok((url, range))
}

/// The value at `time` of `values`, which are sorted by time.
fn at(values: &[(i64, Option<f64>)], time: i64) -> Option<f64> {
    let index = values.binary_search_by_key(&time, |&(time, _)| time).ok()?;
    values.get(index)?.1
}

fn timestamp(second: i64) -> Option<Timestamp> {
    Timestamp::from_second(second).ok()
}

impl Timeline {
    fn responses(&self) -> Vec<UptimeResponse> {
        self.responses
            .iter()
            .filter_map(|&(time, seconds)| {
                Some(UptimeResponse {
                    timestamp: timestamp(time)?,
                    seconds,
                })
            })
            .collect()
    }

    fn outage(&self, outage: &Outage) -> UptimeOutage {
        UptimeOutage {
            start: outage.start.and_then(timestamp),
            end: outage.end.and_then(timestamp),
            reason: reason(
                at(&self.failed_status, outage.last_failure),
                at(&self.failed_duration, outage.last_failure),
            ),
        }
    }
}

fn unchecked(span: &Unchecked) -> Option<UptimeUnchecked> {
    Some(UptimeUnchecked {
        start: timestamp(span.start)?,
        end: timestamp(span.end)?,
    })
}

/// When a URL did not answer and how fast it did over the last day or week, as Prometheus
/// Blackbox Exporter sees it from inside the cluster, once a minute. Always `200` once the
/// parameters are valid. Who may read the measurements: see
/// `GET /api/v1/projects/{project}/services/{kind}/{name}/metrics`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/uptime/history", tag = "projects",
    operation_id = "getDomainUptimeHistory",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           UptimeHistoryParams),
    responses((status = 200, body = UptimeHistory), Problems<400>, Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<UptimeHistory>, ApiError> {
    let (url, range) = asked(raw.as_deref())?;
    let namespace = named(&project)?;
    let now = (state.clock)().as_second();
    let page = state
        .history
        .read(
            cluster.as_ref(),
            &namespace,
            OverTime {
                now,
                url: &url,
                range,
            },
        )
        .await;
    let mut answer = UptimeHistory {
        id: format!("projects/{project}/uptime/history"),
        url,
        metrics_error: None,
        history_unavailable: page.unavailable,
        step: range.step(),
        responses: Vec::new(),
        outages: Vec::new(),
        unchecked: Vec::new(),
    };
    match page.answer {
        Ok(readings) => {
            let from = now - range.seconds();
            let found: Spans = spans(&readings.success, now);
            answer.responses = readings.responses();
            answer.outages = found
                .outages
                .iter()
                .filter(|outage| outage.end.is_none_or(|end| end > from))
                .map(|outage| readings.outage(outage))
                .collect();
            answer.unchecked = found
                .unchecked
                .iter()
                .filter(|span| span.end > from)
                .filter_map(unchecked)
                .collect();
        }
        Err(missed) => answer.metrics_error = Some(missed),
    }
    answer.history_unavailable = crate::history::HistoryUnavailable::reason(
        page.unavailable,
        answer.metrics_error.as_ref(),
        answer.responses.iter().all(|r| r.seconds.is_none())
            && answer.outages.is_empty()
            && answer.unchecked.is_empty(),
    );
    Ok(Json(answer))
}
