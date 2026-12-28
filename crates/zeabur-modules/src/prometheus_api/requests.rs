//! The requests Traefik sent to a service, from the series that the Request metrics component of
//! Zeabur Catalog writes to its VictoriaMetrics [request-metrics].
//!
//! Each sample is the total of one minute, not a counter, so a step is a `sum_over_time`:
//!
//! - `service_requests` has the requests by Kubernetes Service and status class (`2xx`, `5xx`). A
//!   minute without a request has no sample.
//! - `service_request_duration_seconds_bucket` has the same requests by duration, as histogram
//!   buckets (`le` or `vmrange`).
//! - `service_requests_counted` has a sample for each namespace and minute that was counted, also
//!   without a request. It tells "no requests" from "not counted".
//!
//! Code `0` is a WebSocket connection, whose duration is how long it was open. It says nothing of
//! how fast the service answers, so it is left out.
//!
//! [request-metrics]: https://github.com/zeabur-oss/catalog/tree/main/components/request-metrics

use std::collections::BTreeMap;

#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
use serde_json::Value;

use super::{PrometheusRange, StoreError, samples, series_by};

/// The seconds each sample covers.
const MINUTE: i64 = 60;

/// How far back the last counted minute is looked for: as long as the component keeps history.
const HISTORY: &str = "7d";

/// The seconds between two points of `range`: at least a minute, as each sample covers one.
#[must_use]
pub const fn step(range: PrometheusRange) -> i64 {
    let step = range.step();
    if step < MINUTE { MINUTE } else { step }
}

/// The end of each step of `range`, oldest first, up to `now` rounded down to a step. The start of
/// the range is not one: that step would have the requests from before the range.
#[must_use]
pub fn times(range: PrometheusRange, now: i64) -> Vec<i64> {
    range.times_every(step(range), now).split_off(1)
}

/// The queries of one service's requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queries {
    /// Instant: when a minute was last counted in the namespace. Plain PromQL, so a store without
    /// the component answers it too, with nothing.
    pub last_counted: String,
    /// Range: the minutes counted in each step.
    pub counted: String,
    /// Range: the requests of each step by status class.
    pub requests: String,
    /// Range: the duration that half and 95% of a step's requests stay within, in seconds.
    pub latency: String,
    /// Instant, at the range's end: [`Queries::latency`] of the whole range, or of the part that
    /// the caller asks for.
    pub range_latency: String,
}

/// The request counts and durations for these Services. [`Queries::range_latency`] covers the last
/// `window` seconds.
#[must_use]
pub fn queries(
    namespace: &crate::prometheus_api::Namespace,
    services: &[String],
    range: PrometheusRange,
    window: i64,
) -> Queries {
    let step = step(range);
    let counted = format!("service_requests_counted{{namespace=\"{namespace}\"}}");
    let mine = format!(
        "namespace=\"{namespace}\",service=~\"{}\",code!=\"0\"",
        services
            .iter()
            .map(|name| super::literal_pattern(name))
            .collect::<Vec<_>>()
            .join("|")
    );
    let latency = |seconds: i64| {
        // Prometheus uses le. VictoriaMetrics also accepts vmrange.
        let buckets = format!(
            "sum by (le, vmrange) \
             (sum_over_time(service_request_duration_seconds_bucket{{{mine}}}[{seconds}s]))"
        );
        let quantile = |q: &str| {
            format!(
                r#"label_replace(histogram_quantile({q}, {buckets}), "quantile", "{q}", "__name__", ".*")"#
            )
        };
        format!("{} or {}", quantile("0.5"), quantile("0.95"))
    };
    Queries {
        last_counted: format!("max(max_over_time(timestamp({counted})[{HISTORY}:1m]))"),
        counted: format!("max by (namespace) (count_over_time({counted}[{step}s]))"),
        requests: format!("sum by (code) (sum_over_time(service_requests{{{mine}}}[{step}s]))"),
        latency: latency(step),
        range_latency: latency(window),
    }
}

/// The durations that half and 95% of the requests stay within, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Quantiles {
    /// Half of them.
    pub p50: Option<f64>,
    /// 95% of them.
    pub p95: Option<f64>,
}

/// The requests of one step that was counted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// The step's end, in Unix seconds.
    pub at: i64,
    /// All requests.
    pub requests: f64,
    /// Those answered with a 5xx.
    pub server_errors: f64,
    /// Their durations; none without a request.
    pub latency: Quantiles,
}

/// The points at `times`, oldest first, from the answers to [`Queries::counted`],
/// [`Queries::requests`] and [`Queries::latency`]. A step that was not counted has no point.
///
/// # Errors
///
/// When an answer is an error or not a matrix.
#[expect(
    clippy::disallowed_types,
    reason = "the answers are the store's JSON bodies, read as typed results"
)]
pub fn points(
    counted: &Value,
    requests: &Value,
    latency: &Value,
    times: &[i64],
) -> Result<Vec<Point>, StoreError> {
    let counted = series_by(counted, "namespace", times, 1.0)?;
    let requests = series_by(requests, "code", times, 1.0)?;
    let latency = series_by(latency, "quantile", times, 1.0)?;
    let at = |series: Option<&Vec<Option<f64>>>, i: usize| {
        series.and_then(|values| values.get(i).copied().flatten())
    };
    Ok(times
        .iter()
        .enumerate()
        .filter_map(|(i, &time)| {
            let answered: Vec<f64> = requests.values().filter_map(|v| at(Some(v), i)).collect();
            let was_counted = counted.values().any(|v| at(Some(v), i).is_some());
            (was_counted || !answered.is_empty()).then(|| Point {
                at: time,
                requests: answered.iter().sum(),
                server_errors: at(requests.get("5xx"), i).unwrap_or_default(),
                latency: Quantiles {
                    p50: at(latency.get("0.5"), i),
                    p95: at(latency.get("0.95"), i),
                },
            })
        })
        .collect())
}

/// The answer to [`Queries::range_latency`].
///
/// # Errors
///
/// When the answer is an error or not a vector.
#[expect(
    clippy::disallowed_types,
    reason = "the answer is the store's JSON body, read as typed results"
)]
pub fn quantiles(answer: &Value) -> Result<Quantiles, StoreError> {
    let found: BTreeMap<String, f64> = samples(answer)?
        .into_iter()
        .map(|sample| (sample.label("quantile").to_owned(), sample.value))
        .collect();
    Ok(Quantiles {
        p50: found.get("0.5").copied(),
        p95: found.get("0.95").copied(),
    })
}

/// The answer to [`Queries::last_counted`], in Unix seconds; `None` when no minute was counted.
///
/// # Errors
///
/// When the answer is an error or not a vector.
#[expect(
    clippy::disallowed_types,
    reason = "the answer is the store's JSON body, read as typed results"
)]
pub fn last_counted(answer: &Value) -> Result<Option<i64>, StoreError> {
    Ok(samples(answer)?
        .first()
        .map(|sample| super::seconds(sample.value)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TIMES: [i64; 3] = [60, 120, 180];

    fn matrix(label: &str, series: &[(&str, &[(i64, &str)])]) -> Value {
        let result: Vec<Value> = series
            .iter()
            .map(|(name, values)| json!({"metric": {label: name}, "values": values}))
            .collect();
        json!({"status": "success", "data": {"resultType": "matrix", "result": result}})
    }

    #[test]
    fn a_counted_step_without_requests_is_zero_and_one_not_counted_has_no_point() {
        let counted = matrix("namespace", &[("shop", &[(60, "1"), (120, "1")])]);
        let requests = matrix("code", &[("2xx", &[(60, "7")]), ("5xx", &[(60, "3")])]);
        let latency = matrix(
            "quantile",
            &[("0.5", &[(60, "0.02")]), ("0.95", &[(60, "0.4")])],
        );
        let points = points(&counted, &requests, &latency, &TIMES).unwrap();
        assert_eq!(
            points,
            [
                Point {
                    at: 60,
                    requests: 10.0,
                    server_errors: 3.0,
                    latency: Quantiles {
                        p50: Some(0.02),
                        p95: Some(0.4)
                    },
                },
                Point {
                    at: 120,
                    requests: 0.0,
                    server_errors: 0.0,
                    latency: Quantiles::default(),
                },
            ]
        );
    }

    #[test]
    fn requests_are_shown_before_their_minute_is_marked_as_counted() {
        let none = matrix("namespace", &[]);
        let requests = matrix("code", &[("2xx", &[(180, "4")])]);
        let points = points(&none, &requests, &none, &TIMES).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!((points[0].at, points[0].requests), (180, 4.0));
    }

    #[test]
    fn a_step_is_never_shorter_than_the_minute_a_sample_covers() {
        assert_eq!(step(PrometheusRange::Hour), 60);
        assert_eq!(step(PrometheusRange::Week), 1_800);
    }

    #[test]
    fn the_steps_cover_the_range_and_nothing_before_it() {
        for range in [PrometheusRange::Hour, PrometheusRange::Week] {
            let now = 1_800_000_000;
            let times = times(range, now);
            let (first, last) = (times[0], times[times.len() - 1]);
            assert_eq!(last, now);
            assert_eq!(first - step(range), now - range.seconds());
        }
    }

    #[test]
    fn queries_name_the_namespace_and_each_service_and_leave_out_websockets() {
        let services = ["web".to_owned(), "web-headless".to_owned()];
        let queries = queries(
            &crate::prometheus_api::Namespace::parse("shop").unwrap(),
            &services,
            PrometheusRange::Day,
            PrometheusRange::Day.seconds(),
        );
        assert_eq!(
            queries.requests,
            "sum by (code) (sum_over_time(service_requests{namespace=\"shop\",service=~\"web|web-headless\",code!=\"0\"}[300s]))"
        );
        assert!(queries.range_latency.contains("[86400s]"));
        for query in [&queries.latency, &queries.range_latency] {
            assert!(query.contains("sum by (le, vmrange)"));
            assert!(query.contains("histogram_quantile(0.5,"));
            assert!(query.contains("histogram_quantile(0.95,"));
        }
    }

    #[test]
    fn a_store_the_component_never_wrote_to_has_no_last_minute() {
        let empty = json!({"status": "success", "data": {"resultType": "vector", "result": []}});
        assert_eq!(last_counted(&empty), Ok(None));
        let error = json!({"status": "error", "error": "too many series"});
        assert_eq!(last_counted(&error).unwrap_err().message, "too many series");
    }
}
