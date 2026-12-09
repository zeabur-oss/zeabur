//! A service's log history: lines its pods wrote, also pods since replaced, from the cluster's
//! VictoriaLogs.
//!
//! # Who can see it
//!
//! VictoriaLogs keeps every namespace's lines and has no notion of people. So it is read the way
//! usage history is read (see [`crate::services::metrics`]).
//!
//! - Through Zeabur Proxy (`crates/zeabur-proxy`), when Zeabur has one. Zeabur hands it the
//!   person's token, the proxy asks kube-apiserver whether they may `get` `logs.proxy.zeabur.com`
//!   in the project's namespace, and reads that namespace's lines only. Developers and anyone with
//!   Kubernetes' `view` have that right (the chart's `zeabur-proxy-logs-reader`), the same people
//!   who may read the pods' logs (`pods/log`); Viewers do not.
//! - Otherwise, as the person, so the right that decides is `get` on `services/proxy` for the log
//!   store's Service. That is the right to read every project's logs, which only people who may see
//!   the whole cluster should have. Zeabur in the cluster reads the store at its Service's address
//!   after asking kube-apiserver whether the person has that right (`crate::settings::store_text`);
//!   Zeabur on a person's computer reads through kube-apiserver's service proxy.

use axum::extract::{RawQuery, State};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::prometheus_api::{PrometheusRange, pod_pattern};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::services::metrics::{HistorySource, HistoryVia};
use crate::services::store::{LOGS, Source, fetch, read};
use crate::settings::{StoreRead, StoreState};

/// The most lines one history holds.
const MAX_LINES: u32 = 1000;

/// Whether the history could be read, as the person. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LogHistoryState {
    /// It was read.
    Available,
    /// There is no log store: no such Service, and Zeabur Proxy has none either
    /// (`proxy.logs.enabled`).
    NotInstalled,
    /// The person may not read the log history: `get` on `logs.proxy.zeabur.com` in the project's
    /// namespace through Zeabur Proxy, else `get` on the log store's `services/proxy`.
    Unreadable,
    /// Zeabur Proxy, kube-apiserver or VictoriaLogs did not answer, or refused the query.
    Unavailable,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogHistoryLine {
    /// When it was written.
    pub written_at: Timestamp,
    /// The pod that wrote it, which may be gone.
    pub pod: String,
    /// Its container.
    pub container: String,
    /// The line.
    pub message: String,
}

/// A service's log lines over a range, every pod's, also those replaced since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogHistory {
    /// `projects/{project}/services/{kind}/{name}/logs/history`.
    pub id: String,
    /// Whether it could be read.
    pub state: LogHistoryState,
    /// The log store.
    pub source: HistorySource,
    /// The range.
    pub range: PrometheusRange,
    /// The lines, oldest first: the newest ones when there were more than `limit`.
    pub lines: Vec<LogHistoryLine>,
    /// The most lines returned.
    pub limit: u32,
    /// Whether there were more lines in the range than returned.
    pub truncated: bool,
    /// Zeabur Proxy's, kube-apiserver's or VictoriaLogs' words when it was not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The right the person lacks, when they may not read the history.
    pub errors: Vec<Status>,
}

/// The parameters of a log history (for the description; parsed by hand).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct LogHistoryParams {
    /// `1h` (the default), `6h`, `24h` or `7d`.
    range: Option<String>,
    /// Only this container's lines.
    container: Option<String>,
    /// The most lines, 1,000 at most (the default).
    limit: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
struct Params {
    range: PrometheusRange,
    container: Option<String>,
    limit: u32,
}

fn bad(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

fn params(raw: Option<&str>) -> Result<Params, ApiError> {
    let mut params = Params {
        range: PrometheusRange::Hour,
        container: None,
        limit: MAX_LINES,
    };
    for (key, value) in form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "range" => {
                params.range = PrometheusRange::parse(&value).ok_or_else(|| {
                    bad(format!(
                        "`range` must be `1h`, `6h`, `24h` or `7d`, not {value:?}."
                    ))
                })?;
            }
            "container" => {
                if !zeabur_core::dns::is_dns_label(&value) {
                    return Err(bad(format!("{value:?} is not a container's name.")));
                }
                params.container = Some(value.into_owned());
            }
            "limit" => {
                params.limit = value
                    .parse::<u32>()
                    .ok()
                    .filter(|limit| (1..=MAX_LINES).contains(limit))
                    .ok_or_else(|| {
                        bad(format!(
                            "`limit` must be a whole number from 1 to {MAX_LINES}, not {value:?}."
                        ))
                    })?;
            }
            _ => {}
        }
    }
    Ok(params)
}

/// The LogsQL for the lines of the pods `pods` matches (from [`pod_pattern`]) in `project`, in
/// `container` when one is named. All are checked names, so they need no escaping beyond the
/// pattern's own. The namespace is a stream filter on the field the collector sets from the
/// pod's own metadata, which a line cannot change.
fn logsql(project: &str, pods: &str, container: Option<&str>) -> String {
    let pods =
        format!("{{kubernetes.pod_namespace=\"{project}\"}} kubernetes.pod_name:~\"^{pods}$\"");
    match container {
        Some(container) => format!("{pods} kubernetes.container_name:=\"{container}\""),
        None => pods,
    }
}

/// The query string of the store's request.
fn request(query: &str, start: i64, limit: u32) -> String {
    form_urlencoded::Serializer::new(String::new())
        .append_pair("query", query)
        .append_pair("start", &start.to_string())
        .append_pair("limit", &limit.to_string())
        .finish()
}

/// The store's path for the lines.
const QUERY_PATH: &str = "/select/logsql/query";

/// One line of VictoriaLogs' answer; a field it lacks reads as empty.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Entry {
    #[serde(rename = "_time")]
    time: String,
    #[serde(rename = "kubernetes.pod_name")]
    pod: String,
    #[serde(rename = "kubernetes.container_name")]
    container: String,
    #[serde(rename = "_msg")]
    message: String,
}

/// The lines of VictoriaLogs' answer (one JSON object per line), oldest first. Lines that are
/// not such objects are skipped.
fn lines(body: &[u8]) -> Vec<LogHistoryLine> {
    let mut lines: Vec<LogHistoryLine> = body
        .split(|&b| b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Entry>(line).ok())
        .filter_map(|entry| {
            Some(LogHistoryLine {
                written_at: entry.time.parse().ok()?,
                pod: entry.pod,
                container: entry.container,
                message: entry.message,
            })
        })
        .collect();
    lines.sort_by_key(|line| line.written_at);
    lines
}

/// What a service's pods logged over the last hour, 6 hours, day or week, also pods replaced
/// since, as you, from the cluster's VictoriaLogs. Always `200` once the parameters are valid:
/// `state` says when there is no log store, you may not read the history (`unreadable` names the
/// right), or it did not answer. With Zeabur Proxy, the right is `get` on `logs.proxy.zeabur.com`
/// in the project's namespace, which project developers have; otherwise it is `get` on the log
/// store's `services/proxy`, which is reading every project's logs.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/logs/history",
    tag = "services", operation_id = "getServiceLogHistory",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("kind" = String, Path, description = "`deployment`, `statefulset`, `daemonset`, `job` or `cronjob` (any case)"),
           ("name" = String, Path),
           LogHistoryParams),
    responses((status = 200, body = LogHistory),
              Problems<400>))]
pub(crate) async fn history(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path((project, kind, name)): Path<(String, String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Json<LogHistory>, ApiError> {
    let params = params(raw.as_deref())?;
    if !zeabur_core::dns::is_dns_label(&project) {
        return Err(bad(format!("{project:?} is not a project's name.")));
    }
    let pods = pod_pattern(&kind, &name).ok_or_else(|| {
        bad(format!(
            "Log history is kept for Deployments, StatefulSets, DaemonSets, Jobs and CronJobs \
             with a Kubernetes name, not {kind} {name:?}."
        ))
    })?;
    let store = &state.settings.logs_store;
    let mut history = LogHistory {
        id: format!(
            "projects/{project}/services/{}/{name}/logs/history",
            kind.to_ascii_lowercase()
        ),
        state: LogHistoryState::Available,
        source: HistorySource {
            service: store.to_string(),
            via: HistoryVia::ServiceProxy,
        },
        range: params.range,
        lines: Vec::new(),
        limit: params.limit,
        truncated: false,
        message: None,
        errors: Vec::new(),
    };
    let start = (state.clock)()
        .as_second()
        .saturating_sub(params.range.seconds());
    let encoded = request(
        &logsql(&project, &pods, params.container.as_deref()),
        start,
        params.limit,
    );
    // The log store is the chart's setting, never one chosen in Settings.
    let direct = Source::Store(StoreRead {
        cluster: cluster.as_ref(),
        service: store,
        direct: state.store_http.as_deref(),
    });
    let through_proxy = match (&state.zeabur_proxy, &handoff) {
        (Some(proxy), Some(handoff)) => Some(Source::Proxy(
            proxy.as_ref(),
            &handoff.token,
            project.as_str(),
            LOGS,
        )),
        _ => None,
    };
    let (body, proxied) = read(through_proxy, direct, |source| {
        Box::pin(fetch(source, QUERY_PATH, &encoded))
    })
    .await;
    if proxied {
        history.source.via = HistoryVia::ZeaburProxy;
    }
    match body {
        Ok(body) => {
            history.lines = lines(body.as_bytes());
            history.truncated =
                u32::try_from(history.lines.len()).unwrap_or(u32::MAX) >= params.limit;
        }
        Err(missed) => {
            let (state, refusal, message) = missed.into_failure();
            history.state = match state {
                StoreState::Available => LogHistoryState::Available,
                StoreState::NotConfigured => LogHistoryState::NotInstalled,
                StoreState::Unreadable => LogHistoryState::Unreadable,
                StoreState::Unavailable => LogHistoryState::Unavailable,
            };
            history.message = Some(message);
            history.errors.extend(refusal);
        }
    }
    Ok(Json(history))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_query_names_the_services_pods_and_the_container() {
        let pods = pod_pattern("Deployment", "web.v2").unwrap();
        assert_eq!(
            logsql("shop", &pods, None),
            r#"{kubernetes.pod_namespace="shop"} kubernetes.pod_name:~"^web[.]v2-[a-z0-9]{1,10}-[a-z0-9]{5}$""#
        );
        assert_eq!(
            logsql("shop", "db-[0-9]+", Some("postgres")),
            r#"{kubernetes.pod_namespace="shop"} kubernetes.pod_name:~"^db-[0-9]+$" kubernetes.container_name:="postgres""#
        );
        assert_eq!(
            request("*", 1_700_000_000, 50),
            "query=*&start=1700000000&limit=50"
        );
    }

    #[test]
    fn parameters_are_checked() {
        assert_eq!(
            params(Some("range=24h&container=app&limit=10")).unwrap(),
            Params {
                range: PrometheusRange::Day,
                container: Some("app".to_owned()),
                limit: 10
            }
        );
        assert_eq!(params(None).unwrap().limit, MAX_LINES);
        for bad in [
            "range=2h",
            "container=a%22b",
            "container=App",
            "limit=0",
            "limit=1001",
            "limit=x",
        ] {
            assert!(params(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn lines_come_oldest_first_whatever_their_precision() {
        let second = json!({"_time":"2026-10-22T14:44:10.9Z","_msg":"second","kubernetes.pod_name":"web-1","kubernetes.container_name":"app"});
        let first = json!({"_time":"2026-10-22T14:44:10.123456789Z","_msg":"first","kubernetes.pod_name":"web-0","kubernetes.container_name":"app"});
        let body = format!("{second}\nnot json\n{first}\n");
        let lines = lines(body.as_bytes());
        assert_eq!(
            lines.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(lines[0].pod, "web-0");
    }
}
