//! When a URL did not answer, and how fast it did, from the checks of the last 7 days.
//!
//! The checks run once a minute, so they are read minute by minute: a time stands for the minute
//! that ends there.

use serde::Serialize;
use utoipa::ToSchema;

use crate::prometheus_api::PrometheusRange;

/// The seconds between two checks, and between two of [`minutes`].
pub const MINUTE: i64 = 60;

/// Checks this many seconds apart, or more, have stopped in between. Less is a late scrape.
const STOPPED: i64 = 300;

/// The seconds after which the exporter gives up: `timeout` of Zeabur Catalog's `http_2xx`
/// (`fixtures/charts/blackbox-exporter.yaml`).
const TIMEOUT: f64 = 5.0;

/// The exporter measures from just after the timeout starts, so a check that timed out may take
/// slightly less.
const TIMEOUT_MARGIN: f64 = 0.05;

/// The range queries of one URL. Each answers one series, by `namespace`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queries {
    /// On [`minutes`]: `0` for a minute in which a check failed, else `1`.
    pub success: String,
    /// On [`minutes`]: the HTTP status of the failed checks; `0` without one.
    pub failed_status: String,
    /// On [`minutes`]: the seconds the failed checks took.
    pub failed_duration: String,
    /// On [`steps`]: the average seconds of the checks that got an answer.
    pub responses: String,
}

/// The queries for `url` of the project `namespace`, a DNS label, so it needs no quoting.
#[must_use]
pub fn queries(namespace: &str, url: &str, range: PrometheusRange) -> Queries {
    let labels = format!(
        "{{namespace=\"{namespace}\",instance=~\"{}\"}}",
        pattern(url)
    );
    let success = format!("min_over_time(probe_success{labels}[{MINUTE}s])");
    let status = format!("max_over_time(probe_http_status_code{labels}[{MINUTE}s])");
    let duration = format!("max_over_time(probe_duration_seconds{labels}[{MINUTE}s])");
    let when = |value: &str, answered: u8| {
        format!("{value} and on (namespace, instance) ({success} == {answered})")
    };
    Queries {
        success: format!("min by (namespace) ({success})"),
        failed_status: format!("max by (namespace) ({})", when(&status, 0)),
        failed_duration: format!("max by (namespace) ({})", when(&duration, 0)),
        responses: format!(
            "avg by (namespace) (avg_over_time(({})[{}s:{MINUTE}s]))",
            when(&duration, 1),
            range.step()
        ),
    }
}

/// The regular expression, in a PromQL string, of `url` with and without a `/` at its end.
fn pattern(url: &str) -> String {
    let literal: String = url
        .trim_end_matches('/')
        .chars()
        .map(|c| match c {
            '.' => "[.]".to_owned(),
            ':' | '/' | '-' | '_' => c.to_string(),
            _ if c.is_ascii_alphanumeric() => c.to_string(),
            _ => format!("\\\\x{{{:x}}}", u32::from(c)),
        })
        .collect();
    format!("{literal}/?")
}

/// The minutes of the last 7 days, oldest first.
#[must_use]
pub fn minutes(now: i64) -> Vec<i64> {
    PrometheusRange::Week.times_every(MINUTE, now)
}

/// The end of each step of `range`, oldest first.
#[must_use]
pub fn steps(range: PrometheusRange, now: i64) -> Vec<i64> {
    range.times(now).split_off(1)
}

/// A time in which every check failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outage {
    /// The first check that failed; `None` when it began before the minutes read.
    pub start: Option<i64>,
    /// The last check that failed.
    pub last_failure: i64,
    /// When a check got an answer again, or the checks stopped; `None` while it lasts.
    pub end: Option<i64>,
}

/// A time in which no check ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unchecked {
    /// Its start.
    pub start: i64,
    /// Its end.
    pub end: i64,
}

/// What the checks of a URL say of the minutes read, each newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spans {
    /// When it did not answer.
    pub outages: Vec<Outage>,
    /// When it was not checked, since the first check.
    pub unchecked: Vec<Unchecked>,
}

/// The outages in `minutes` (oldest first, the value of [`Queries::success`] where a check ran)
/// and the times without a check, until `now`.
#[must_use]
pub fn spans(minutes: &[(i64, Option<f64>)], now: i64) -> Spans {
    let checks: Vec<(i64, bool)> = minutes
        .iter()
        .filter_map(|&(time, value)| Some((time, value? >= 1.0)))
        .collect();
    let first_check = checks.first().map(|&(time, _)| time);
    // Whether checks ran before the minutes read too.
    let checked_before = minutes
        .first()
        .zip(first_check)
        .is_some_and(|(&(start, _), first)| first - start < STOPPED);

    // Each run is the checks between two stops.
    let runs: Vec<&[(i64, bool)]> = checks
        .chunk_by(|(before, _), (after, _)| after - before < STOPPED)
        .collect();
    let mut outages = Vec::new();
    for run in &runs {
        let mut stretches = run.chunk_by(|(_, a), (_, b)| a == b).peekable();
        while let Some(stretch) = stretches.next() {
            let (Some(&(start, false)), Some(&(last_failure, _))) =
                (stretch.first(), stretch.last())
            else {
                continue;
            };
            let answered = stretches
                .peek()
                .and_then(|next| next.first())
                .map(|&(time, _)| time);
            let stopped = (now - last_failure >= STOPPED).then_some(last_failure + MINUTE);
            outages.push(Outage {
                start: (Some(start) != first_check || !checked_before).then_some(start),
                last_failure,
                end: answered.or(stopped),
            });
        }
    }
    let resumed = runs
        .iter()
        .skip(1)
        .filter_map(|run| run.first())
        .map(|&(time, _)| time)
        .chain([now]);
    let mut unchecked: Vec<Unchecked> = runs
        .iter()
        .filter_map(|run| run.last())
        .zip(resumed)
        .filter(|&(&(last, _), end)| end - last >= STOPPED)
        .map(|(&(last, _), end)| Unchecked {
            start: last + MINUTE,
            end,
        })
        .collect();
    outages.reverse();
    unchecked.reverse();
    Spans { outages, unchecked }
}

/// Why a check failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OutageReason {
    /// The answer was not a 2xx.
    Status {
        /// Its HTTP status.
        status: u16,
    },
    /// No answer came in time.
    Timeout,
}

/// Why a check with this `probe_http_status_code` and `probe_duration_seconds` failed; `None` when
/// they do not say.
#[must_use]
pub fn reason(status: Option<f64>, duration: Option<f64>) -> Option<OutageReason> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an HTTP status has three digits, and `as` saturates"
    )]
    let status = status? as u16;
    match status {
        0 => duration
            .is_some_and(|seconds| seconds >= TIMEOUT - TIMEOUT_MARGIN)
            .then_some(OutageReason::Timeout),
        200..=299 => None,
        status => Some(OutageReason::Status { status }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spans of minutes from 0: `.` answered, `x` failed, ` ` no check. The last one ends now.
    fn read(minutes: &str) -> Spans {
        let minutes: Vec<(i64, Option<f64>)> = (0..)
            .step_by(60)
            .zip(minutes.chars().map(|c| match c {
                '.' => Some(1.0),
                'x' => Some(0.0),
                _ => None,
            }))
            .collect();
        spans(&minutes, minutes.last().unwrap().0)
    }

    /// The outages of [`read`] as minutes: start, last failure, end.
    fn outages(minutes: &str) -> Vec<(Option<i64>, i64, Option<i64>)> {
        read(minutes)
            .outages
            .iter()
            .map(|o| {
                (
                    o.start.map(|t| t / 60),
                    o.last_failure / 60,
                    o.end.map(|t| t / 60),
                )
            })
            .collect()
    }

    fn unchecked(minutes: &str) -> Vec<(i64, i64)> {
        read(minutes)
            .unchecked
            .iter()
            .map(|gap| (gap.start / 60, gap.end / 60))
            .collect()
    }

    #[test]
    fn one_failed_check_is_an_outage_of_a_minute() {
        assert_eq!(
            outages("..x..xx."),
            [(Some(5), 6, Some(7)), (Some(2), 2, Some(3))]
        );
        assert_eq!(unchecked("..x..xx."), []);
    }

    #[test]
    fn a_late_scrape_neither_splits_nor_ends_an_outage() {
        assert_eq!(outages(".x   x ."), [(Some(1), 5, Some(7))]);
        assert_eq!(unchecked(".x   x ."), []);
    }

    #[test]
    fn an_outage_lasts_while_the_last_check_failed_and_is_recent() {
        assert_eq!(outages("..xx"), [(Some(2), 3, None)]);
        assert_eq!(outages("..xx    "), [(Some(2), 3, None)]);
    }

    #[test]
    fn an_outage_ends_when_the_checks_stop() {
        assert_eq!(outages("..xx     "), [(Some(2), 3, Some(4))]);
        assert_eq!(unchecked("..xx     "), [(4, 8)]);
        // It fails again once the checks are back.
        assert_eq!(
            outages(".x     x."),
            [(Some(7), 7, Some(8)), (Some(1), 1, Some(2))]
        );
        assert_eq!(unchecked(".x     x."), [(2, 7)]);
    }

    #[test]
    fn an_outage_from_before_the_first_minute_has_no_start() {
        assert_eq!(outages(" xx.."), [(None, 2, Some(3))]);
    }

    #[test]
    fn an_outage_from_the_first_check_ever_starts_there() {
        assert_eq!(outages("       xx.."), [(Some(7), 8, Some(9))]);
        assert_eq!(unchecked("       xx.."), []);
    }

    #[test]
    fn without_a_check_there_is_nothing_to_say() {
        assert_eq!(outages("         "), []);
        assert_eq!(unchecked("         "), []);
    }

    #[test]
    fn a_reason_is_a_status_or_the_timeout_and_never_a_guess() {
        assert_eq!(
            reason(Some(502.0), Some(0.1)),
            Some(OutageReason::Status { status: 502 })
        );
        assert_eq!(reason(Some(0.0), Some(4.9999)), Some(OutageReason::Timeout));
        // Refused, or the name does not resolve.
        assert_eq!(reason(Some(0.0), Some(0.01)), None);
        assert_eq!(reason(Some(200.0), Some(5.0)), None);
        assert_eq!(reason(None, Some(5.0)), None);
    }

    #[test]
    fn a_url_selects_itself_whatever_it_holds() {
        assert_eq!(
            pattern("https://shop.example.com:8443/"),
            "https://shop[.]example[.]com:8443/?"
        );
        assert_eq!(
            pattern("http://a\"}|b"),
            "http://a\\\\x{22}\\\\x{7d}\\\\x{7c}b/?"
        );
    }
}
