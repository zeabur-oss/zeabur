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
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_model::Listed;
use zeabur_modules::prometheus_api::{PrometheusRange, pod_pattern};

use crate::access::Handoff;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::services::metrics::{HistorySource, HistoryVia};
use crate::services::store::{Backend, LOGS, Source, fetch, read};
use crate::settings::StoreRead;

/// The most lines one history holds.
const MAX_LINES: u32 = 1000;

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
    /// The log store.
    pub source: HistorySource,
    /// The range; absent when `from` and `to` were given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<PrometheusRange>,
    /// The lines, oldest first: the newest ones when there were more than `limit`. Not read:
    /// `404` when there is no log store, a refusal when the person may not read it (`get` on
    /// `logs.proxy.zeabur.com` in the project's namespace through Zeabur Proxy, else `get` on the
    /// log store's `services/proxy`), else what did not answer.
    pub lines: Listed<LogHistoryLine>,
    /// The most lines returned.
    pub limit: u32,
    /// Whether there were more lines in the range than returned.
    pub truncated: bool,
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
    /// Lines from this time, with `to`, instead of `range`.
    from: Option<Timestamp>,
    /// Lines before this time, up to seven days after `from`.
    to: Option<Timestamp>,
    /// Only this container's lines.
    container: Option<String>,
    /// The most lines, 1,000 at most (the default).
    limit: Option<u32>,
}

/// Which time is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    /// The last hour, 6 hours, day or week.
    Last(PrometheusRange),
    /// From the first time, up to but without the second.
    Between(Timestamp, Timestamp),
}

impl Span {
    /// Reads `range`, or `from` and `to`; the last hour without any.
    pub(crate) fn parse(
        range: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Self, ApiError> {
        let time = |text: &str| {
            text.parse::<Timestamp>().map_err(|_invalid| {
                bad(format!(
                    "`from` and `to` must be times such as 2026-12-25T08:39:51Z, not {text:?}."
                ))
            })
        };
        match (range, from, to) {
            (None, None, None) => Ok(Self::Last(PrometheusRange::Hour)),
            (Some(range), None, None) => {
                PrometheusRange::parse(range)
                    .map(Self::Last)
                    .ok_or_else(|| {
                        bad(format!(
                            "`range` must be `1h`, `6h`, `24h` or `7d`, not {range:?}."
                        ))
                    })
            }
            (None, Some(from), Some(to)) => {
                let (from, to) = (time(from)?, time(to)?);
                if from >= to {
                    return Err(bad("`from` must be before `to`.".to_owned()));
                }
                if to.duration_since(from)
                    > SignedDuration::from_secs(PrometheusRange::Week.seconds())
                {
                    let mut error = bad("Choose a time range of seven days or less.".to_owned());
                    error.0.why = Some(zeabur_core::message::Message::new("problem.why.log-range"));
                    return Err(error);
                }
                Ok(Self::Between(from, to))
            }
            _ => Err(bad("Give `range`, or both `from` and `to`.".to_owned())),
        }
    }

    /// Its start and end, for a request at `now`.
    pub(crate) fn times(self, now: Timestamp) -> (Timestamp, Timestamp) {
        match self {
            Self::Last(range) => (
                Timestamp::from_second(now.as_second().saturating_sub(range.seconds()))
                    .unwrap_or_default(),
                now,
            ),
            Self::Between(from, to) => (from, to),
        }
    }

    /// The range, when it is one.
    const fn range(self) -> Option<PrometheusRange> {
        match self {
            Self::Last(range) => Some(range),
            Self::Between(..) => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Params {
    span: Span,
    container: Option<String>,
    limit: u32,
}

pub(crate) fn bad(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

fn params(raw: Option<&str>) -> Result<Params, ApiError> {
    let mut params = Params {
        span: Span::Last(PrometheusRange::Hour),
        container: None,
        limit: MAX_LINES,
    };
    let (mut range, mut from, mut to) = (None, None, None);
    for (key, value) in form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "range" => range = Some(value.into_owned()),
            "from" => from = Some(value.into_owned()),
            "to" => to = Some(value.into_owned()),
            "container" => {
                if !zeabur_core::dns::is_dns_label(&value) {
                    return Err(bad(format!("{value:?} is not a container's name.")));
                }
                params.container = Some(value.into_owned());
            }
            "limit" => {
                params.limit = limit(&value)?;
            }
            _ => {}
        }
    }
    params.span = Span::parse(range.as_deref(), from.as_deref(), to.as_deref())?;
    Ok(params)
}

/// How many lines or requests to read, [`MAX_LINES`] at most.
pub(crate) fn limit(text: &str) -> Result<u32, ApiError> {
    text.parse::<u32>()
        .ok()
        .filter(|limit| (1..=MAX_LINES).contains(limit))
        .ok_or_else(|| {
            bad(format!(
                "`limit` must be a whole number from 1 to {MAX_LINES}, not {text:?}."
            ))
        })
}

/// The log store, through Zeabur Proxy when Zeabur has one and as the person. It is the chart's
/// setting, never one chosen in Settings.
pub(crate) fn sources<'a>(
    state: &'a AppState,
    cluster: &'a dyn Cluster,
    handoff: Option<&'a Handoff>,
    project: &'a str,
    backend: Backend,
) -> (Option<Source<'a>>, Source<'a>) {
    let direct = Source::Store(StoreRead {
        cluster,
        service: &state.settings.logs_store,
        direct: state.store_http.as_deref(),
    });
    let through_proxy = match (&state.zeabur_proxy, handoff) {
        (Some(proxy), Some(handoff)) => Some(Source::Proxy(
            proxy.as_ref(),
            &handoff.token,
            project,
            backend,
        )),
        _ => None,
    };
    (through_proxy, direct)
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
fn request(query: &str, (start, end): (Timestamp, Timestamp), limit: u32) -> String {
    form_urlencoded::Serializer::new(String::new())
        .append_pair("query", query)
        .append_pair("start", &start.to_string())
        .append_pair("end", &end.to_string())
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

/// What a service's pods logged over the last hour, 6 hours, day or week, or between two times,
/// also pods replaced since, as you, from the cluster's VictoriaLogs. Always `200` once the
/// parameters are valid: `state` says when there is no log store, you may not read the history
/// (`unreadable` names the right), or it did not answer. With Zeabur Proxy, the right is `get` on
/// `logs.proxy.zeabur.com` in the project's namespace, which project developers have; otherwise it
/// is `get` on the log store's `services/proxy`, which is reading every project's logs.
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
        source: HistorySource {
            service: store.to_string(),
            via: HistoryVia::ServiceProxy,
        },
        range: params.span.range(),
        lines: Listed::Items(Vec::new()),
        limit: params.limit,
        truncated: false,
    };
    let encoded = request(
        &logsql(&project, &pods, params.container.as_deref()),
        params.span.times((state.clock)()),
        params.limit,
    );
    let (through_proxy, direct) =
        sources(&state, cluster.as_ref(), handoff.as_ref(), &project, LOGS);
    let (body, proxied) = read(through_proxy, direct, |source| {
        Box::pin(fetch(source, QUERY_PATH, &encoded))
    })
    .await;
    if proxied {
        history.source.via = HistoryVia::ZeaburProxy;
    }
    history.lines = body
        .map(|body| lines(body.as_bytes()))
        .map_err(Status::from)
        .into();
    history.truncated = history
        .lines
        .items()
        .is_some_and(|lines| u32::try_from(lines.len()).unwrap_or(u32::MAX) >= params.limit);
    Ok(Json(history))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn between(from: &str, to: &str) -> (Timestamp, Timestamp) {
        (from.parse().unwrap(), to.parse().unwrap())
    }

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
            request(
                "*",
                between("2026-12-25T08:39:41Z", "2026-12-25T08:40:01.5Z"),
                50
            ),
            "query=*&start=2026-12-25T08%3A39%3A41Z&end=2026-12-25T08%3A40%3A01.5Z&limit=50"
        );
    }

    #[test]
    fn parameters_are_checked() {
        assert_eq!(
            params(Some("range=24h&container=app&limit=10")).unwrap(),
            Params {
                span: Span::Last(PrometheusRange::Day),
                container: Some("app".to_owned()),
                limit: 10
            }
        );
        assert_eq!(params(None).unwrap().limit, MAX_LINES);
        let (from, to) = between("2026-12-25T08:39:41Z", "2026-12-25T08:40:01Z");
        assert_eq!(
            params(Some("from=2026-12-25T08:39:41Z&to=2026-12-25T08:40:01Z"))
                .unwrap()
                .span,
            Span::Between(from, to)
        );
        for bad in [
            "range=2h",
            "from=2026-12-25T08:39:41Z",
            "from=2026-12-25T08:39:41Z&to=2026-12-25T08:39:41Z",
            "from=yesterday&to=today",
            "range=1h&from=2026-12-25T08:39:41Z&to=2026-12-25T08:40:01Z",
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
