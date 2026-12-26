//! A service's requests one by one, from Traefik's access log in the log store.
//!
//! The lines are Traefik's, and one pod writes those of every project, so the query is written by
//! `zeabur_proxy::requests` alone, from the project, the service's Kubernetes Services and values
//! that are never read as LogsQL. The store is read the same way, by the same people, as in
//! [`crate::services::logs`].

use axum::extract::{RawQuery, State};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_model::{Listed, WorkloadKind, id};
use zeabur_proxy::namespace::Namespace;
use zeabur_proxy::requests::{Endpoint, MAX_SEARCH, QUERY_PATH, RequestsQuery, StatusClass};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::projects::not_found;
use crate::services::logs::{Span, bad, limit, sources};
use crate::services::metrics::{HistorySource, HistoryVia};
use crate::services::store::{Missed, REQUESTS, Source, fetch, read};

/// The requests returned when no limit is given.
const DEFAULT_LIMIT: u32 = 100;

/// One request Traefik sent to a service.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRequest {
    /// When it reached Traefik.
    pub started_at: Timestamp,
    /// When its answer was sent, or its connection closed.
    pub ended_at: Timestamp,
    /// Seconds between the two.
    pub duration: f64,
    /// The status code of the answer. Absent for a WebSocket connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// The method (`GET`).
    pub method: String,
    /// The domain.
    pub host: String,
    /// The path, without the query string: Traefik does not log it.
    pub path: String,
    /// The protocol (`HTTP/2.0`).
    pub protocol: String,
    /// The address it came from: the visitor's, or that of a proxy before Traefik.
    pub client_address: String,
    /// The size of the request's body, in bytes.
    pub request_bytes: u64,
    /// The size of the answer's body, in bytes.
    pub response_bytes: u64,
}

/// How many requests there were, by class of status code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct RequestCounts {
    /// All of them, also WebSocket connections.
    pub all: u64,
    /// Answered with a 2xx.
    #[serde(rename = "2xx")]
    pub success: u64,
    /// Answered with a 3xx.
    #[serde(rename = "3xx")]
    pub redirection: u64,
    /// Answered with a 4xx.
    #[serde(rename = "4xx")]
    pub client_error: u64,
    /// Answered with a 5xx.
    #[serde(rename = "5xx")]
    pub server_error: u64,
}

/// The requests Traefik sent to a service. Requests that do not pass Traefik, such as those
/// between services of a project, are not among them.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRequestLog {
    /// `projects/{project}/services/{kind}/{name}/logs/requests`.
    pub id: String,
    /// The log store.
    pub source: HistorySource,
    /// The start of the time read.
    pub start: Timestamp,
    /// Its end.
    pub end: Timestamp,
    /// The requests, the last to end first. Not read: `404` when there is no log store, a refusal
    /// when the person may not read it (as in `GET …/logs/history`), else what did not answer; or
    /// why the project's Services, which tell whose requests they are, could not be read.
    pub requests: Listed<ServiceRequest>,
    /// How many match the search and the duration, whatever `status` and `limit` are. Absent when
    /// the requests were not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<RequestCounts>,
    /// The most requests returned.
    pub limit: u32,
    /// Whether there may be more than returned.
    pub truncated: bool,
}

/// The parameters of a request list (for the description; parsed by hand).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, utoipa::IntoParams)]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub(crate) struct RequestLogParams {
    /// `1h` (the default), `6h`, `24h` or `7d`.
    range: Option<String>,
    /// Requests that ended from this time, with `to`, instead of `range`.
    from: Option<Timestamp>,
    /// Requests that ended before this time, up to seven days after `from`.
    to: Option<Timestamp>,
    /// Only those answered with this class of status code: `1xx`, `2xx`, `3xx`, `4xx` or `5xx`.
    status: Option<String>,
    /// Only those whose method and path (`POST /api/checkout`) contain this text, in any case.
    search: Option<String>,
    /// Only those that took longer than this many milliseconds, without WebSocket connections.
    slower_than: Option<u32>,
    /// The most requests, 100 by default and 1,000 at most.
    limit: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
struct Params {
    span: Span,
    status: Option<StatusClass>,
    search: Option<String>,
    slower_than: Option<u32>,
    limit: u32,
}

fn params(raw: Option<&str>) -> Result<Params, ApiError> {
    let (mut range, mut from, mut to) = (None, None, None);
    let mut params = Params {
        span: Span::parse(None, None, None)?,
        status: None,
        search: None,
        slower_than: None,
        limit: DEFAULT_LIMIT,
    };
    for (key, value) in form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "range" => range = Some(value.into_owned()),
            "from" => from = Some(value.into_owned()),
            "to" => to = Some(value.into_owned()),
            "status" => {
                params.status = Some(StatusClass::parse(&value).ok_or_else(|| {
                    bad(format!(
                        "`status` must be `1xx`, `2xx`, `3xx`, `4xx` or `5xx`, not {value:?}."
                    ))
                })?);
            }
            "search" => {
                let text = value.trim();
                if text.len() > MAX_SEARCH || text.chars().any(char::is_control) {
                    return Err(bad(format!(
                        "`search` must be one line of at most {MAX_SEARCH} bytes."
                    )));
                }
                params.search = (!text.is_empty()).then(|| text.to_owned());
            }
            "slowerThan" => {
                let milliseconds = value.parse::<u32>().ok().filter(|value| *value > 0);
                params.slower_than = Some(milliseconds.ok_or_else(|| {
                    bad(format!(
                        "`slowerThan` must be a whole number of milliseconds from 1, not {value:?}."
                    ))
                })?);
            }
            "limit" => params.limit = limit(&value)?,
            _ => {}
        }
    }
    params.span = Span::parse(range.as_deref(), from.as_deref(), to.as_deref())?;
    Ok(params)
}

/// One line of Traefik's access log, as `VictoriaLogs` returns it: every value is a string.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Entry {
    #[serde(rename = "StartUTC")]
    start: String,
    duration: String,
    downstream_status: String,
    request_method: String,
    request_host: String,
    request_path: String,
    request_protocol: String,
    client_host: String,
    request_content_size: String,
    downstream_content_size: String,
}

impl From<Entry> for Option<ServiceRequest> {
    fn from(entry: Entry) -> Self {
        let started_at: Timestamp = entry.start.parse().ok()?;
        let duration = SignedDuration::from_nanos(entry.duration.parse().ok()?);
        Some(ServiceRequest {
            started_at,
            ended_at: started_at.checked_add(duration).ok()?,
            duration: duration.as_secs_f64(),
            status: entry
                .downstream_status
                .parse()
                .ok()
                .filter(|status| *status > 0),
            method: entry.request_method,
            host: entry.request_host,
            path: entry.request_path,
            protocol: entry.request_protocol,
            client_address: entry.client_host,
            request_bytes: entry.request_content_size.parse().unwrap_or_default(),
            response_bytes: entry.downstream_content_size.parse().unwrap_or_default(),
        })
    }
}

/// How many requests got one status code, as `VictoriaLogs` returns it.
#[derive(Deserialize)]
struct StatusEntry {
    #[serde(rename = "DownstreamStatus")]
    status: String,
    requests: String,
}

fn counts(entries: &[StatusEntry]) -> RequestCounts {
    let mut counts = RequestCounts::default();
    for entry in entries {
        let requests: u64 = entry.requests.parse().unwrap_or_default();
        counts.all += requests;
        match entry.status.as_bytes().first() {
            Some(b'2') => counts.success += requests,
            Some(b'3') => counts.redirection += requests,
            Some(b'4') => counts.client_error += requests,
            Some(b'5') => counts.server_error += requests,
            _ => {}
        }
    }
    counts
}

/// The query string of the store's own request.
fn stored(query: &RequestsQuery) -> String {
    let mut encoded = form_urlencoded::Serializer::new(String::new());
    encoded.append_pair("query", &query.logsql());
    for (key, value) in [("start", query.start), ("end", query.end)] {
        if let Some(value) = value {
            encoded.append_pair(key, &value.to_string());
        }
    }
    if let Some(limit) = query.limit {
        encoded.append_pair("limit", &limit.to_string());
    }
    encoded.finish()
}

/// The lines `query` finds: Zeabur Proxy gets its values, the store its LogsQL.
async fn ask<T: DeserializeOwned>(
    source: Source<'_>,
    query: &RequestsQuery,
) -> Result<Vec<T>, Missed> {
    let body = match source {
        Source::Proxy(..) => fetch(source, query.endpoint.path(), &query.parameters()).await?,
        Source::Store(_) => fetch(source, QUERY_PATH, &stored(query)).await?,
    };
    body.lines()
        .filter(|line| !line.is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .map_err(|error| Missed::Failed(Status::from_code(502, error.to_string())))
}

/// The requests Traefik sent to a service, one by one, as you, from its access log in the
/// cluster's VictoriaLogs. The requests are those to the Kubernetes Services that select the
/// workload, so two workloads behind one Service have the same. Always `200` once the parameters
/// are valid: `requests` says when there is no log store, you may not read it, or it did not
/// answer. The rights are those of `GET
/// /api/v1/projects/{project}/services/{kind}/{name}/logs/history`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/logs/requests",
    tag = "services", operation_id = "getServiceRequestLog",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("kind" = String, Path, description = "`deployment`, `statefulset`, `daemonset`, `job` or `cronjob` (any case)"),
           ("name" = String, Path),
           RequestLogParams),
    responses((status = 200, body = ServiceRequestLog),
              Problems<400>, Problems<404>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path((project, kind, name)): Path<(String, String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ServiceRequestLog>, ApiError> {
    let params = params(raw.as_deref())?;
    let Some(workload_kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let namespace = Namespace::parse(&project)
        .map_err(|_invalid| bad(format!("{project:?} is not a project's name.")))?;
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

    let (start, end) = params.span.times((state.clock)());
    let mut answer = ServiceRequestLog {
        id: format!(
            "{}/logs/requests",
            id::service(&project, workload_kind, &name)
        ),
        source: HistorySource {
            service: state.settings.logs_store.to_string(),
            via: HistoryVia::ServiceProxy,
        },
        start,
        end,
        requests: Listed::Items(Vec::new()),
        counts: Some(RequestCounts::default()),
        limit: params.limit,
        truncated: false,
    };
    if let Some(unread) = document.document.unread("services") {
        answer.requests = Listed::Error(unread.clone());
        answer.counts = None;
        return Ok(Json(answer));
    }
    // Without a Kubernetes Service, no request can reach it through Traefik.
    if service.endpoint_names.is_empty() {
        return Ok(Json(answer));
    }

    let listed = RequestsQuery {
        endpoint: Endpoint::List,
        namespace,
        services: service.endpoint_names.clone(),
        status: params.status,
        search: params.search,
        slower_than: params.slower_than,
        start: Some(start),
        end: Some(end),
        limit: Some(params.limit),
    };
    let counted = RequestsQuery {
        endpoint: Endpoint::Statuses,
        status: None,
        limit: None,
        ..listed.clone()
    };
    let (through_proxy, direct) = sources(
        &state,
        cluster.as_ref(),
        handoff.as_ref(),
        &project,
        REQUESTS,
    );
    let (listed, counted) = (&listed, &counted);
    let (found, proxied) = read(through_proxy, direct, |source| {
        Box::pin(async move {
            futures_util::try_join!(
                ask::<Entry>(source, listed),
                ask::<StatusEntry>(source, counted)
            )
        })
    })
    .await;
    if proxied {
        answer.source.via = HistoryVia::ZeaburProxy;
    }
    match found {
        Ok((entries, statuses)) => {
            answer.truncated = u32::try_from(entries.len()).unwrap_or(u32::MAX) >= params.limit;
            let mut requests: Vec<ServiceRequest> =
                entries.into_iter().filter_map(Into::into).collect();
            // The store orders by the second in which a request ended.
            requests.sort_by_key(|request| std::cmp::Reverse(request.ended_at));
            answer.requests = Listed::Items(requests);
            answer.counts = Some(counts(&statuses));
        }
        Err(missed) => {
            answer.requests = Err(Status::from(missed)).into();
            answer.counts = None;
        }
    }
    Ok(Json(answer))
}
