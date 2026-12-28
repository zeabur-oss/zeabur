//! The metrics questions. Only the grant supplies the namespace.
use std::collections::BTreeMap;
use std::slice::from_ref;

#[expect(clippy::disallowed_types, reason = "the metrics store's JSON answer")]
use serde_json::Value;
use serde_json::json;
use zeabur_core::problem::Status;
use zeabur_modules::blackbox_exporter as blackbox;
use zeabur_modules::blackbox_exporter::history::{self, MINUTE};
use zeabur_modules::prometheus_api::requests::{self, Point, Quantiles};
use zeabur_modules::prometheus_api::{
    self, PodPattern, PrometheusRange, PrometheusRestart, PrometheusSample, PrometheusSeries,
    QUERY, QUERY_RANGE, Query, StoreError, series_by,
};

use super::access::Authorized;
use super::{Question, Right};

fn unexpected(error: StoreError) -> Status {
    Status::from_code(502, error.message)
}

/// How far before its time a point of a range query can read, besides its step. The longest
/// window is a step, at least two minutes, or a step of one-minute windows.
const BEFORE_STEP: i64 = 2 * MINUTE;

/// The seconds from the project's creation to `end`. An instant query has to keep its window
/// within them.
fn age<Q>(source: &Authorized<'_, Q>, end: i64) -> i64
where
    Q: Question,
{
    end.saturating_sub(source.since().as_second())
}

/// The answer to `promql`, over `times` with `over` (their step) or at an instant. A time whose
/// window starts before the project is left out.
/// `VictoriaMetrics` adds `extra_label` to every selector.
/// <https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#prometheus-querying-api-enhancements>
#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
async fn ask<Q: Question>(
    source: &Authorized<'_, Q>,
    promql: &str,
    times: &[i64],
    over: Option<i64>,
) -> Result<Value, Status> {
    let reach = over.map_or(1, |step| step.saturating_add(BEFORE_STEP));
    let mut whole = times
        .iter()
        .copied()
        .filter(|&time| age(source, time) >= reach);
    let Some(start) = whole.next() else {
        let kind = if over.is_some() { "matrix" } else { "vector" };
        return Ok(json!({"status": "success", "data": {"resultType": kind, "result": []}}));
    };
    let end = whole.next_back().unwrap_or(start);
    let (path, encoded) = {
        let mut encoded = form_urlencoded::Serializer::new(String::new());
        encoded
            .append_pair("query", promql)
            .append_pair("extra_label", &format!("namespace={}", source.namespace()));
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
    let body = source.get(path, &encoded).await?;
    serde_json::from_str(&body).map_err(|error| Status::from_code(502, error.to_string()))
}

pub(crate) struct Usage<'a> {
    pub pods: PodPattern,
    pub range: PrometheusRange,
    pub times: &'a [i64],
}

async fn query(
    source: &Authorized<'_, Usage<'_>>,
    query: &Query,
    range: PrometheusRange,
    times: &[i64],
) -> Result<Vec<PrometheusSeries>, Status> {
    let answer = ask(source, &query.promql, times, Some(range.step())).await?;
    prometheus_api::series(&answer, times, query.scale).map_err(unexpected)
}

impl Question for Usage<'_> {
    type Output = (
        Vec<PrometheusSeries>,
        Vec<PrometheusSeries>,
        Option<Vec<PrometheusRestart>>,
        i64,
    );
    const NAME: &'static str = "usage";
    const RIGHT: Right = Right::Metrics;
    async fn ask(source: &Authorized<'_, Self>) -> Result<Self::Output, Status> {
        let Usage {
            ref pods,
            range,
            times,
        } = *source.question();
        let queries = prometheus_api::queries(source.namespace(), pods, range);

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
        Ok((cpu, memory, restarts, queries.cpu_window))
    }
}

pub(crate) struct Charts<'a> {
    pub unread: Option<&'a Status>,
    pub services: &'a [String],
    pub range: PrometheusRange,
    pub now: i64,
    pub times: &'a [i64],
}

/// What the store knows of a service's requests.
#[derive(Default)]
pub(crate) struct ChartData {
    pub last_counted: Option<i64>,
    pub points: Vec<Point>,
    pub latency: Quantiles,
}

impl Question for Charts<'_> {
    type Output = ChartData;
    const NAME: &'static str = "requests";
    const RIGHT: Right = Right::Metrics;
    async fn ask(source: &Authorized<'_, Self>) -> Result<Self::Output, Status> {
        let Charts {
            services,
            range,
            now,
            times,
            unread,
        } = *source.question();
        if let Some(error) = unread {
            return Err(error.clone());
        }
        let end = times.last().copied().unwrap_or_default();
        let window = range.seconds().min(age(source, end));
        let queries = requests::queries(source.namespace(), services, range, window);
        let step = requests::step(range);

        let last_counted = ask(source, &queries.last_counted, &[now], None).await?;
        let Some(last_counted) = requests::last_counted(&last_counted)
            .map_err(unexpected)?
            .filter(|&at| age(source, at) >= 0)
        else {
            return Ok(ChartData::default());
        };
        let (counted, answered, latency, range_latency) = futures_util::try_join!(
            ask(source, &queries.counted, times, Some(step)),
            ask(source, &queries.requests, times, Some(step)),
            ask(source, &queries.latency, times, Some(step)),
            ask(source, &queries.range_latency, from_ref(&end), None),
        )?;
        Ok(ChartData {
            last_counted: Some(last_counted),
            points: requests::points(&counted, &answered, &latency, times).map_err(unexpected)?,
            latency: requests::quantiles(&range_latency).map_err(unexpected)?,
        })
    }
}

/// The store's answers, by URL.
#[derive(Default)]
pub(crate) struct Measurements {
    pub up: BTreeMap<String, f64>,
    pub duration: BTreeMap<String, f64>,
    pub answered: BTreeMap<String, f64>,
}

fn by_url(samples: Vec<PrometheusSample>) -> BTreeMap<String, f64> {
    samples
        .into_iter()
        .map(|sample| {
            (
                sample.label("instance").trim_end_matches('/').to_owned(),
                sample.value,
            )
        })
        .collect()
}

pub(crate) struct Uptime {
    pub now: i64,
}

impl Question for Uptime {
    type Output = Measurements;
    const NAME: &'static str = "uptime";
    const RIGHT: Right = Right::Metrics;
    async fn ask(source: &Authorized<'_, Self>) -> Result<Self::Output, Status> {
        let now = source.question().now;
        let queries = blackbox::queries(source.namespace(), age(source, now));

        let instant = async |promql: &str| {
            let answer = ask(source, promql, &[now], None).await?;
            prometheus_api::samples(&answer)
                .map(by_url)
                .map_err(unexpected)
        };
        let (up, duration, answered) = futures_util::try_join!(
            instant(&queries.up),
            instant(&queries.duration),
            instant(&queries.answered),
        )?;
        Ok(Measurements {
            up,
            duration,
            answered,
        })
    }
}

/// The store's answers: the times of a query, each with its value.
#[derive(Default)]
pub(crate) struct Timeline {
    pub success: Vec<(i64, Option<f64>)>,
    pub failed_status: Vec<(i64, Option<f64>)>,
    pub failed_duration: Vec<(i64, Option<f64>)>,
    pub responses: Vec<(i64, Option<f64>)>,
}

pub(crate) struct OverTime<'a> {
    pub now: i64,
    pub url: &'a str,
    pub range: PrometheusRange,
}

impl Question for OverTime<'_> {
    type Output = Timeline;
    const NAME: &'static str = "uptime-history";
    const RIGHT: Right = Right::Metrics;
    async fn ask(source: &Authorized<'_, Self>) -> Result<Self::Output, Status> {
        let OverTime { now, url, range } = *source.question();
        let queries = history::queries(source.namespace(), url, range);
        let minutes = &history::minutes(now);
        let steps = &history::steps(range, now);
        let step = range.step();

        let values = async |promql: &str, times: &[i64], step: i64| {
            let answer = ask(source, promql, times, Some(step)).await?;
            let series = series_by(&answer, "namespace", times, 1.0).map_err(unexpected)?;
            let values = series.into_values().next();
            Ok::<_, Status>(
                times
                    .iter()
                    .copied()
                    .zip(values.unwrap_or_else(|| vec![None; times.len()]))
                    .collect(),
            )
        };
        let (success, failed_status, failed_duration, responses) = futures_util::try_join!(
            values(&queries.success, minutes, MINUTE),
            values(&queries.failed_status, minutes, MINUTE),
            values(&queries.failed_duration, minutes, MINUTE),
            values(&queries.responses, steps, step),
        )?;
        Ok(Timeline {
            success,
            failed_status,
            failed_duration,
            responses,
        })
    }
}
