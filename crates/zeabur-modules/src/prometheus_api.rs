//! A Prometheus-compatible metrics store: what a service used over time, and how full disks are.
//!
//! History comes from the Prometheus HTTP API's range queries [prom-api], disks from its instant
//! queries ([`samples`]). Prometheus and
//! VictoriaMetrics serve the same API [vm-single]; Zeabur's recommendation installs
//! VictoriaMetrics.
//!
//! # Fixed queries
//!
//! The queries are Zeabur's, never a person's: one project's namespace and one service's pods,
//! by name. They read the series the kubelet's cAdvisor endpoint exports, which every
//! Prometheus-compatible stack scrapes ([kps-values], [vmks-values]), so they need no recording
//! rule:
//!
//! - CPU: `rate` of `container_cpu_usage_seconds_total`, summed per pod, in nanocores.
//! - Memory: the highest `container_memory_working_set_bytes` of each step (`max_over_time`),
//!   summed per pod, so a climb just before an out-of-memory kill is not averaged away.
//! - Restarts (Extended): `increase` of kube-state-metrics'
//!   `kube_pod_container_status_restarts_total`, and whether the last termination was `OOMKilled`
//!   (`kube_pod_container_status_last_terminated_reason`) [ksm-pod]. Without kube-state-metrics
//!   there are none of these series, and the answer says restarts are unknown, not zero.
//!
//! Series without a `container` (the pod's cgroup) or an `image` (the pause container) are left
//! out, as the kubernetes-mixin rules leave them out [mixin-rules].
//!
//! # A service's pods
//!
//! Pods are matched by the names their controllers give them, so pods a rollout replaced still
//! count: `<name>-<template hash>-<5>` for a Deployment, `<name>-<ordinal>` for a StatefulSet,
//! and a random five-character suffix for DaemonSets and Jobs. A Job can add an index before
//! the suffix. A CronJob run adds a timestamp, prefixed with `manual-` for a manual run
//! [k8s-generate-name]. Another service with the same name pattern can match too.
//!
//! # Ranges
//!
//! Four ranges, each with a step that gives 240 to 360 points per series, far under
//! Prometheus' 11,000 [prom-api]: 1 hour at 15 s, 6 hours at 1 min, 24 hours at 5 min, 7 days at
//! 30 min.
//!
//! [prom-api]: https://prometheus.io/docs/prometheus/latest/querying/api/
//! [vm-single]: https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/
//! [kps-values]: https://github.com/prometheus-community/helm-charts/blob/main/charts/kube-prometheus-stack/values.yaml
//! [vmks-values]: https://github.com/VictoriaMetrics/helm-charts/blob/master/charts/victoria-metrics-k8s-stack/values.yaml
//! [ksm-pod]: https://github.com/kubernetes/kube-state-metrics/blob/main/docs/metrics/workload/pod-metrics.md
//! [mixin-rules]: https://github.com/kubernetes-monitoring/kubernetes-mixin/blob/master/rules/apps.libsonnet
//! [k8s-generate-name]: https://kubernetes.io/docs/reference/using-api/api-concepts/#generated-values

use std::collections::BTreeMap;

use serde::de::value::{self, StrDeserializer};
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "the metrics store's JSON answer, decoded here"
)]
use serde_json::Value;
use utoipa::ToSchema;

use crate::{HttpApi, Module};

pub mod requests;

/// A namespace is a [DNS label](https://kubernetes.io/docs/concepts/overview/working-with-objects/names/#dns-label-names).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Namespace(String);

impl Namespace {
    /// Checks the name before it enters a query.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        zeabur_model::kernel::dns::is_dns_label(name).then(|| Self(name.to_owned()))
    }

    /// The checked name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Namespace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// node-exporter's filesystems at the kubelet mount points.
pub const NODE_FILESYSTEMS: &str = "{__name__=~\"node_filesystem_(size|free|avail)_bytes\",\
     mountpoint=~\"/var/lib/kubelet|/var/lib|/var|/\"}";

/// The kubelet's volume metrics for the claims in `namespace`, a Kubernetes name, or in every one.
#[must_use]
pub fn volume_query(namespace: Option<&Namespace>) -> String {
    let within = namespace.map_or_else(String::new, |n| format!(",namespace=\"{n}\""));
    format!("{{__name__=~\"kubelet_volume_stats_(capacity|used|available)_bytes\"{within}}}")
}

/// A literal regular expression inside a PromQL string.
pub(crate) fn literal_pattern(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '.' => "[.]".to_owned(),
            ':' | '/' | '-' | '_' => c.to_string(),
            _ if c.is_ascii_alphanumeric() => c.to_string(),
            _ => format!("\\\\x{{{:x}}}", u32::from(c)),
        })
        .collect()
}

/// A pod selector made from a workload name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodPattern(String);

impl std::fmt::Display for PodPattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The module.
pub static MODULE: Module = Module {
    id: "prometheus-api",
    component: Some("victoria-metrics"),
    capability: "metrics",
    reads: &[],
    http: &[PROMETHEUS_HTTP],
};

/// The Prometheus HTTP API, version 1. `/api/v1/status/buildinfo` answers on Prometheus and on
/// VictoriaMetrics, without a query, so it tells whether a store is there.
pub const PROMETHEUS_HTTP: HttpApi = HttpApi {
    name: "prometheus-http/v1",
    probe: "/api/v1/status/buildinfo",
};

/// The path of a range query.
pub const QUERY_RANGE: &str = "/api/v1/query_range";

/// The path of an instant query.
pub const QUERY: &str = "/api/v1/query";

// The API's `range` parameter, by its serde names. The doc comments are the schema's descriptions.
/// How far back a history reaches.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
pub enum PrometheusRange {
    /// The last hour, a point every 15 s.
    #[default]
    #[serde(rename = "1h")]
    Hour,
    /// The last 6 hours, a point a minute.
    #[serde(rename = "6h")]
    SixHours,
    /// The last 24 hours, a point every 5 min.
    #[serde(rename = "24h")]
    Day,
    /// The last 7 days, a point every 30 min.
    #[serde(rename = "7d")]
    Week,
}

impl PrometheusRange {
    /// The range its name names: `1h`, `6h`, `24h` or `7d`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::deserialize(StrDeserializer::<value::Error>::new(text)).ok()
    }

    /// Its name, as [`PrometheusRange::parse`] reads it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hour => "1h",
            Self::SixHours => "6h",
            Self::Day => "24h",
            Self::Week => "7d",
        }
    }

    /// Its length in seconds.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        match self {
            Self::Hour => 3_600,
            Self::SixHours => 21_600,
            Self::Day => 86_400,
            Self::Week => 604_800,
        }
    }

    /// The seconds between two points.
    #[must_use]
    pub const fn step(self) -> i64 {
        match self {
            Self::Hour => 15,
            Self::SixHours => 60,
            Self::Day => 300,
            Self::Week => 1_800,
        }
    }

    /// The times of its points, ending at `now` rounded down to a step, oldest first.
    #[must_use]
    pub fn times(self, now: i64) -> Vec<i64> {
        self.times_every(self.step(), now)
    }

    /// As [`PrometheusRange::times`], with a point every `step` seconds.
    #[must_use]
    pub fn times_every(self, step: i64, now: i64) -> Vec<i64> {
        let end = now.div_euclid(step).saturating_mul(step);
        let start = end.saturating_sub(self.seconds());
        (0..=self.seconds() / step)
            .map(|i| start.saturating_add(i.saturating_mul(step)))
            .collect()
    }
}

/// The regular expression that matches the names of the pods a workload of `kind` named `name`
/// creates, or `None` for another kind or a name that is not a Kubernetes name. PromQL anchors it
/// at both ends.
#[must_use]
pub fn pod_pattern(kind: &str, name: &str) -> Option<PodPattern> {
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.');
    if !plain {
        return None;
    }
    // `.` is the one character of a name that means something in a regular expression.
    let name = name.replace('.', "[.]");
    let suffix = match kind.to_ascii_lowercase().as_str() {
        "deployment" => "-[a-z0-9]{1,10}-[a-z0-9]{5}",
        "statefulset" => "-[0-9]+",
        "daemonset" => "-[a-z0-9]{5}",
        "job" => "-([0-9]+-)?[a-z0-9]{5}",
        "cronjob" => "-(manual-)?[0-9]+-([0-9]+-)?[a-z0-9]{5}",
        _ => return None,
    };
    Some(PodPattern(format!("{name}{suffix}")))
}

/// One range query: its PromQL, and what the series are converted with.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// The PromQL.
    pub promql: String,
    /// What each value is multiplied by (10⁹ for cores to nanocores).
    pub scale: f64,
}

/// The queries of one history.
#[derive(Debug, Clone, PartialEq)]
pub struct Queries {
    /// CPU per pod, in nanocores.
    pub cpu: Query,
    /// The seconds CPU is averaged over.
    pub cpu_window: i64,
    /// Memory per pod, the working set's highest in each step, in bytes.
    pub memory: Query,
    /// Restarts per pod during each step.
    pub restarts: Query,
    /// 1 where a container restarted after an out-of-memory termination.
    pub oom_killed: Query,
}

/// The queries for the pods matching `pods` (from [`pod_pattern`]) in `namespace`, at `range`'s
/// step. `namespace` must be a Kubernetes name (a DNS label), so it needs no quoting.
#[must_use]
pub fn queries(namespace: &Namespace, pods: &PodPattern, range: PrometheusRange) -> Queries {
    let step = range.step();
    // `rate` needs two samples in its window; a store scraping every 30 s has them in 2 minutes.
    let rate_window = step.max(120);
    // At least one sample in each window, also at a 15 s step.
    let sample_window = step.max(60);
    let containers = format!(
        "namespace=\"{namespace}\",pod=~\"{pods}\",container!=\"\",container!=\"POD\",image!=\"\""
    );
    let pods_only = format!("namespace=\"{namespace}\",pod=~\"{pods}\"");
    Queries {
        cpu: Query {
            promql: format!(
                "sum by (pod) (rate(container_cpu_usage_seconds_total{{{containers}}}[{rate_window}s]))"
            ),
            scale: 1e9,
        },
        cpu_window: rate_window,
        memory: Query {
            promql: format!(
                "sum by (pod) (max_over_time(container_memory_working_set_bytes{{{containers}}}[{sample_window}s]))"
            ),
            scale: 1.0,
        },
        restarts: Query {
            promql: format!(
                "sum by (pod) (increase(kube_pod_container_status_restarts_total{{{pods_only}}}[{sample_window}s]))"
            ),
            scale: 1.0,
        },
        oom_killed: Query {
            promql: format!(
                "max by (pod) (kube_pod_container_status_last_terminated_reason{{{pods_only},reason=\"OOMKilled\"}} == 1 \
                 and on (namespace, pod, container) (increase(kube_pod_container_status_restarts_total{{{pods_only}}}[{sample_window}s]) > 0))"
            ),
            scale: 1.0,
        },
    }
}

/// What a store answered that is not a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    /// The store's words (`errorType: error`), or what was wrong with its answer.
    pub message: String,
}

/// One pod's values, one per time of the range; `null` where it had no sample.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrometheusSeries {
    /// The pod.
    pub pod: String,
    /// The values.
    pub values: Vec<Option<f64>>,
}

/// A restart of a pod's container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrometheusRestart {
    /// The pod.
    pub pod: String,
    /// The end of the step it happened in (Unix seconds).
    pub at: i64,
    /// Its container had last ended `OOMKilled` by then: it went over its memory limit.
    pub oom_killed: bool,
}

/// Each pod's values from a range query's answer (`resultType: matrix`), on `times`, multiplied
/// by `scale`. `NaN` and infinities, which PromQL gives for a division by zero, are gaps.
///
/// Edge: the answer is the service proxy's JSON body; `data` reads it as typed results.
///
/// # Errors
///
/// When the store answered `status: error`, or with something else than a matrix.
#[expect(
    clippy::disallowed_types,
    reason = "the answer is the service proxy's JSON body; `data` reads it as typed results"
)]
pub fn series(
    answer: &Value,
    times: &[i64],
    scale: f64,
) -> Result<Vec<PrometheusSeries>, StoreError> {
    Ok(series_by(answer, "pod", times, scale)?
        .into_iter()
        .map(|(pod, values)| PrometheusSeries { pod, values })
        .collect())
}

/// As [`series`], by the value of `label` instead of the pod.
///
/// # Errors
///
/// As [`series`].
#[expect(
    clippy::disallowed_types,
    reason = "the answer is the service proxy's JSON body; `data` reads it as typed results"
)]
pub fn series_by(
    answer: &Value,
    label: &str,
    times: &[i64],
    scale: f64,
) -> Result<BTreeMap<String, Vec<Option<f64>>>, StoreError> {
    let result: Vec<RangeSeries> = data(answer, "matrix", "a range of values")?;
    let index: BTreeMap<i64, usize> = times.iter().enumerate().map(|(i, &t)| (t, i)).collect();
    let mut found: BTreeMap<String, Vec<Option<f64>>> = BTreeMap::new();
    for result in result {
        let Some(name) = result.metric.get(label) else {
            continue;
        };
        let values = found
            .entry(name.clone())
            .or_insert_with(|| vec![None; times.len()]);
        for (time, value) in result.values {
            let value = value.parse::<f64>().ok().filter(|v| v.is_finite());
            if let (Some(&slot), Some(value)) = (index.get(&seconds(time)), value)
                && let Some(cell) = values.get_mut(slot)
            {
                *cell = Some(value * scale);
            }
        }
    }
    Ok(found)
}

/// An answer of the query API [prom-api].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer<T> {
    status: String,
    #[serde(default)]
    error: Option<String>,
    data: Option<AnswerData<T>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnswerData<T> {
    result_type: String,
    result: Vec<T>,
}

/// A series of a range query: its labels and `[time, "value"]` points.
#[derive(Deserialize)]
struct RangeSeries {
    #[serde(default)]
    metric: BTreeMap<String, String>,
    #[serde(default)]
    values: Vec<(f64, String)>,
}

/// A series of an instant query: its labels and its `[time, "value"]`.
#[derive(Deserialize)]
struct InstantSample {
    #[serde(default)]
    metric: BTreeMap<String, String>,
    value: (f64, String),
}

/// The results of a successful answer whose `resultType` is `kind`.
///
/// Edge: the answer is the service proxy's JSON body, read here as typed results.
#[expect(
    clippy::disallowed_types,
    reason = "the answer is the service proxy's JSON body, read here as typed results"
)]
fn data<T: serde::de::DeserializeOwned>(
    answer: &Value,
    kind: &str,
    what: &str,
) -> Result<Vec<T>, StoreError> {
    let not = || StoreError {
        message: format!("the store's answer is not {what} (resultType {kind})"),
    };
    let answer = Answer::<T>::deserialize(answer).map_err(|_unreadable| not())?;
    if answer.status != "success" {
        return Err(StoreError {
            message: answer
                .error
                .unwrap_or_else(|| "the store answered without a status".to_owned()),
        });
    }
    answer
        .data
        .filter(|d| d.result_type == kind)
        .map(|d| d.result)
        .ok_or_else(not)
}

/// One series' value at an instant, with its labels (`__name__` included).
#[derive(Debug, Clone, PartialEq)]
pub struct PrometheusSample {
    /// The labels.
    pub labels: BTreeMap<String, String>,
    /// The value.
    pub value: f64,
}

impl PrometheusSample {
    /// The value of `label`; `""` when the series has none, as PromQL reads it.
    #[must_use]
    pub fn label(&self, label: &str) -> &str {
        self.labels.get(label).map_or("", String::as_str)
    }
}

/// Each series of an instant query's answer (`resultType: vector`). `NaN` and infinities are
/// left out.
///
/// Edge: the answer is the service proxy's JSON body; `data` reads it as typed results.
///
/// # Errors
///
/// When the store answered `status: error`, or with something else than a vector.
#[expect(
    clippy::disallowed_types,
    reason = "the answer is the service proxy's JSON body; `data` reads it as typed results"
)]
pub fn samples(answer: &Value) -> Result<Vec<PrometheusSample>, StoreError> {
    let result: Vec<InstantSample> = data(answer, "vector", "a set of values")?;
    Ok(result
        .into_iter()
        .filter_map(|sample| {
            let value = sample
                .value
                .1
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())?;
            Some(PrometheusSample {
                labels: sample.metric,
                value,
            })
        })
        .collect())
}

/// A point's time: Unix seconds, which Prometheus sends as a number with a fraction.
const fn seconds(value: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Unix seconds of a range's points fit an i64 and have no fraction to keep"
    )]
    let seconds = value.round() as i64;
    seconds
}

/// The restarts in `restarts` (from [`Queries::restarts`]), sorted by time.
///
/// One per run of steps with an increase, at its first step, marked `OOMKilled` where
/// `oom_killed` (from [`Queries::oom_killed`]) says so at that step or the next.
#[must_use]
pub fn restarts(
    restarts: &[PrometheusSeries],
    oom_killed: &[PrometheusSeries],
    times: &[i64],
) -> Vec<PrometheusRestart> {
    let mut out = Vec::new();
    for series in restarts {
        let oom = oom_killed.iter().find(|s| s.pod == series.pod);
        let mut before = false;
        for (i, value) in series.values.iter().enumerate() {
            // `increase` extrapolates: a restart shows as a value near 1, never far under.
            let now = value.is_some_and(|v| v >= 0.5);
            if now && !before {
                let oom_killed = oom.is_some_and(|s| {
                    [i, i.saturating_add(1)]
                        .iter()
                        .any(|&j| s.values.get(j).copied().flatten().is_some_and(|v| v >= 1.0))
                });
                if let Some(&at) = times.get(i) {
                    out.push(PrometheusRestart {
                        pod: series.pod.clone(),
                        at,
                        oom_killed,
                    });
                }
            }
            before = now;
        }
    }
    out.sort_by(|a, b| (a.at, &a.pod).cmp(&(b.at, &b.pod)));
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn ranges_have_their_steps_and_end_on_a_step() {
        for (text, points) in [("1h", 241), ("6h", 361), ("24h", 289), ("7d", 337)] {
            let range = PrometheusRange::parse(text).unwrap();
            let times = range.times(1_760_000_007);
            assert_eq!(times.len(), points, "{text}");
            assert_eq!(times.last().unwrap() % range.step(), 0);
            assert!(*times.last().unwrap() <= 1_760_000_007);
            assert_eq!(times.last().unwrap() - times[0], range.seconds());
        }
        assert_eq!(PrometheusRange::parse("30d"), None);
    }

    #[test]
    fn a_range_is_named_as_serde_names_it() {
        use PrometheusRange::{Day, Hour, SixHours, Week};
        for range in [Hour, SixHours, Day, Week] {
            assert_eq!(serde_json::to_value(range).unwrap(), range.as_str());
            assert_eq!(PrometheusRange::parse(range.as_str()), Some(range));
        }
        assert_eq!(PrometheusRange::default(), Hour);
    }

    #[test]
    fn only_dns_labels_are_namespaces() {
        for good in ["a", "shop", "shop-2", "0", &"a".repeat(63)] {
            assert_eq!(Namespace::parse(good).unwrap().as_str(), good);
        }
        for bad in [
            "",
            "-a",
            "a-",
            "Shop",
            "shop.prod",
            "shop_prod",
            "shop prod",
            "shop\"",
            "shop\n",
            "shöp",
            "shop%2C",
            "shop}",
            &"a".repeat(64),
        ] {
            assert_eq!(Namespace::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn pod_patterns_follow_each_controllers_names() {
        assert_eq!(
            pod_pattern("Deployment", "web").unwrap().to_string(),
            "web-[a-z0-9]{1,10}-[a-z0-9]{5}"
        );
        assert_eq!(
            pod_pattern("statefulset", "db.v2").unwrap().to_string(),
            "db[.]v2-[0-9]+"
        );
        let matches = |kind, name, pod| {
            regex::Regex::new(&format!("^{}$", pod_pattern(kind, name).unwrap()))
                .unwrap()
                .is_match(pod)
        };
        assert!(matches(
            "CronJob",
            "nightly",
            "nightly-manual-1023101530-x2x4z"
        ));
        assert!(matches("CronJob", "nightly", "nightly-12345-x2x4z"));
        assert!(matches("Job", "batch", "batch-0-x2x4z"));
        assert!(matches("Job", "batch", "batch-x2x4z"));
        assert!(!matches("Job", "batch", "batch-other-x2x4z"));
        assert_eq!(pod_pattern("Service", "web"), None);
        // A value that would end the PromQL string or widen the expression is not a name.
        for name in ["web\"}", "web|.*", "Web", ""] {
            assert_eq!(pod_pattern("deployment", name), None, "{name}");
        }
    }

    #[test]
    fn service_names_and_urls_cannot_add_a_second_selector() {
        let project = Namespace::parse("shop").unwrap();
        let attack = r#"x"} or {namespace="bank"#;
        let charts = requests::queries(
            &project,
            &[attack.to_owned()],
            PrometheusRange::Day,
            PrometheusRange::Day.seconds(),
        );
        let uptime =
            crate::blackbox_exporter::history::queries(&project, attack, PrometheusRange::Day);
        for text in [
            charts.last_counted,
            charts.counted,
            charts.requests,
            charts.latency,
            charts.range_latency,
            uptime.success,
            uptime.failed_status,
            uptime.failed_duration,
            uptime.responses,
        ] {
            assert!(text.contains(r#"namespace="shop""#), "{text}");
            assert!(!text.contains(attack), "{text}");
        }
        assert!(pod_pattern("deployment", attack).is_none());
    }

    #[test]
    fn queries_name_the_namespace_and_pods_and_leave_out_pod_cgroups() {
        let q = queries(
            &Namespace::parse("shop").unwrap(),
            &pod_pattern("statefulset", "web").unwrap(),
            PrometheusRange::Hour,
        );
        assert_eq!(
            q.cpu.promql,
            "sum by (pod) (rate(container_cpu_usage_seconds_total{namespace=\"shop\",\
             pod=~\"web-[0-9]+\",container!=\"\",container!=\"POD\",image!=\"\"}[120s]))"
        );
        assert!(
            q.memory
                .promql
                .contains("max_over_time(container_memory_working_set_bytes")
        );
        assert!(q.memory.promql.ends_with("[60s]))"));
        assert_eq!(q.cpu.scale, 1e9);
        assert!(q.oom_killed.promql.contains(
            "and on (namespace, pod, container) (increase(kube_pod_container_status_restarts_total"
        ));
        assert!(q.oom_killed.promql.ends_with("[60s]) > 0))"));
        let q = queries(
            &Namespace::parse("shop").unwrap(),
            &pod_pattern("statefulset", "web").unwrap(),
            PrometheusRange::Week,
        );
        assert!(q.cpu.promql.ends_with("[1800s]))"));
    }

    /// A Prometheus answer with a gap, `NaN`, a point between steps and a series without a pod.
    #[test]
    fn a_matrix_becomes_one_row_of_values_per_pod() {
        let times = [100, 115, 130];
        let answer = json!({"status": "success", "data": {"resultType": "matrix", "result": [
            {"metric": {"pod": "web-b"}, "values": [[100, "0.25"], [130.0, "NaN"]]},
            {"metric": {"pod": "web-a"}, "values": [[115, "0.5"], [120, "9"]]},
            {"metric": {}, "values": [[100, "1"]]}
        ]}});
        let rows = series(&answer, &times, 1_000.0).unwrap();
        assert_eq!(
            rows,
            [
                PrometheusSeries {
                    pod: "web-a".to_owned(),
                    values: vec![None, Some(500.0), None]
                },
                PrometheusSeries {
                    pod: "web-b".to_owned(),
                    values: vec![Some(250.0), None, None]
                },
            ]
        );
    }

    #[test]
    fn a_store_error_keeps_its_words() {
        let answer = json!({"status": "error", "errorType": "bad_data",
            "error": "invalid parameter \"query\": 1:5: parse error"});
        assert_eq!(
            series(&answer, &[0], 1.0).unwrap_err().message,
            "invalid parameter \"query\": 1:5: parse error"
        );
        let vector = json!({"status": "success", "data": {"resultType": "vector", "result": []}});
        assert!(series(&vector, &[0], 1.0).is_err());
    }

    #[test]
    fn a_vector_keeps_each_series_labels_and_leaves_out_what_is_not_a_number() {
        let answer = json!({"status": "success", "data": {"resultType": "vector", "result": [
            {"metric": {"__name__": "up", "instance": "10.0.0.1:9100"}, "value": [1, "1"]},
            {"metric": {"__name__": "up"}, "value": [1, "NaN"]}
        ]}});
        let read = samples(&answer).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].label("instance"), "10.0.0.1:9100");
        assert_eq!(read[0].label("node"), "");
        assert_eq!(read[0].value, 1.0);
        let matrix = json!({"status": "success", "data": {"resultType": "matrix", "result": []}});
        assert!(samples(&matrix).is_err());
    }

    #[test]
    fn restarts_are_one_per_run_and_marked_when_out_of_memory() {
        let times = [0, 15, 30, 45, 60];
        let restarts_of = |pod: &str, values: Vec<Option<f64>>| PrometheusSeries {
            pod: pod.to_owned(),
            values,
        };
        let found = restarts(
            &[
                restarts_of(
                    "a",
                    vec![Some(0.0), Some(1.1), Some(0.9), Some(0.0), Some(2.0)],
                ),
                restarts_of("b", vec![Some(0.0), Some(0.2), None, None, None]),
            ],
            &[restarts_of(
                "a",
                vec![None, None, Some(1.0), Some(1.0), Some(0.0)],
            )],
            &times,
        );
        assert_eq!(
            found,
            [
                PrometheusRestart {
                    pod: "a".to_owned(),
                    at: 15,
                    oom_killed: true
                },
                PrometheusRestart {
                    pod: "a".to_owned(),
                    at: 60,
                    oom_killed: false
                },
            ]
        );
    }
}
