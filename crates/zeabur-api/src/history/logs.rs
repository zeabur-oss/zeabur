//! The questions to `VictoriaLogs`. Zeabur writes all LogsQL: the grant supplies the namespace, and
//! each value a person typed is one quoted string.

use std::fmt::Write as _;

use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::prometheus_api::{Namespace, PodPattern};

use super::access::Authorized;
use super::{Question, Right};

/// Traefik's lines, as Zeabur Catalog installs Traefik and the collector labels them. Traefik
/// writes the requests of all projects in one stream.
const TRAEFIK: &str = r#"{kubernetes.pod_namespace="traefik",kubernetes.container_name="traefik"}"#;

/// The whole stream of such a line, so that a line whose own fields add to its stream is left
/// out. The Request metrics component of Zeabur Catalog counts with the same expression.
const TRAEFIK_STREAM: &str = r#"^\{kubernetes\.container_name="traefik",kubernetes\.pod_name="[^"]*",kubernetes\.pod_namespace="traefik"\}$"#;

/// What the list needs of a line.
const FIELDS: &str = "StartUTC, Duration, DownstreamStatus, RequestMethod, RequestHost, \
                      RequestPath, RequestProtocol, ClientHost, RequestContentSize, \
                      DownstreamContentSize";

/// `text` as a LogsQL string, which reads as Go's.
///
/// <https://docs.victoriametrics.com/victorialogs/logsql/#string-literals>
fn literal(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => quoted.extend(['\\', c]),
            c if c.is_control() => {
                let _infallible = write!(quoted, "\\u{:04x}", u32::from(c));
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// The answer to `query` from the first time up to the second, without what is older than the
/// project. `VictoriaLogs` applies `streams` to every subquery.
/// <https://docs.victoriametrics.com/victorialogs/querying/#extra-filters>
async fn ask<Q: Question>(
    page: &Authorized<'_, Q>,
    query: &str,
    streams: Option<&str>,
    (start, end): (Timestamp, Timestamp),
    limit: Option<u32>,
) -> Result<String, Status> {
    let start = start.max(page.since());
    if start >= end {
        return Ok(String::new());
    }
    let encoded = {
        let mut encoded = form_urlencoded::Serializer::new(String::new());
        encoded
            .append_pair("query", query)
            .append_pair("start", &start.to_string())
            .append_pair("end", &end.to_string());
        if let Some(streams) = streams {
            encoded.append_pair("extra_stream_filters", streams);
        }
        if let Some(limit) = limit {
            encoded.append_pair("limit", &limit.to_string());
        }
        encoded.finish()
    };
    page.get("/select/logsql/query", &encoded).await
}

/// A class of status codes, `1xx` to `5xx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StatusClass(u8);

impl StatusClass {
    /// Reads `1xx` to `5xx`.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.as_bytes() {
            [digit @ b'1'..=b'5', b'x', b'x'] => Some(Self(digit - b'0')),
            _ => None,
        }
    }
}

/// The newest requests to a service, and how many got each status code.
#[derive(Debug, Clone)]
pub(crate) struct RequestList {
    /// Why the service's Kubernetes Services were not read.
    pub unread: Option<Status>,
    /// The names of the service's Kubernetes Services.
    pub services: Vec<String>,
    /// Only those answered with this class of status code. The counts have all classes.
    pub status: Option<StatusClass>,
    /// Only those whose method and path, as `POST /api/checkout`, contain this text in any case.
    pub search: Option<String>,
    /// Only those that took longer, in milliseconds. A WebSocket connection has no such time.
    pub slower_than: Option<u32>,
    /// The first time and the one after the last.
    pub times: (Timestamp, Timestamp),
    /// How many requests.
    pub limit: u32,
}

impl RequestList {
    /// The LogsQL that finds the requests in `project`.
    fn logsql(&self, project: &Namespace, status: Option<StatusClass>) -> String {
        let services: Vec<String> = self.services.iter().map(|name| literal(name)).collect();
        let status = status.map(|StatusClass(digit)| {
            let next = digit + 1;
            format!(" DownstreamStatus:>={digit}00 DownstreamStatus:<{next}00")
        });
        let slower_than = self
            .slower_than
            .map(|ms| format!(" Duration:>{ms}000000 !DownstreamStatus:=0"));
        let search = self.search.as_ref().map(|search| {
            format!(
                " | format \"<lc:RequestMethod> <lc:RequestPath>\" as request | filter request:*{}*",
                literal(&search.to_lowercase())
            )
        });
        format!(
            "{TRAEFIK} KubernetesServiceNamespace:={project} KubernetesServiceName:in({services})\
             {status}{slower_than} | copy _stream as stream | filter stream:~`{TRAEFIK_STREAM}`\
             {search}",
            project = literal(project.as_str()),
            services = services.join(", "),
            status = status.unwrap_or_default(),
            slower_than = slower_than.unwrap_or_default(),
            search = search.unwrap_or_default(),
        )
    }
}

impl Question for RequestList {
    type Output = (String, String);
    const NAME: &'static str = "request-list";
    const RIGHT: Right = Right::Logs;
    async fn ask(page: &Authorized<'_, Self>) -> Result<Self::Output, Status> {
        let list = page.question();
        if let Some(error) = &list.unread {
            return Err(error.clone());
        }
        if list.services.is_empty() {
            return Ok(Self::Output::default());
        }
        let newest = format!(
            "{} | fields _time, {FIELDS}",
            list.logsql(page.namespace(), list.status)
        );
        let counts = format!(
            "{} | stats by (DownstreamStatus) count() as requests",
            list.logsql(page.namespace(), None)
        );
        futures_util::try_join!(
            ask(page, &newest, None, list.times, Some(list.limit)),
            ask(page, &counts, None, list.times, None),
        )
    }
}

/// The newest lines of a service's pods.
#[derive(Debug, Clone)]
pub(crate) struct Lines {
    /// The names of the pods.
    pub pods: PodPattern,
    /// Only this container's lines.
    pub container: Option<String>,
    /// The first time and the one after the last.
    pub times: (Timestamp, Timestamp),
    /// How many lines.
    pub limit: u32,
}

/// The streams of `project`, by the field that the collector sets from the pod's own metadata.
fn streams(project: &Namespace) -> String {
    format!("{{kubernetes.pod_namespace={}}}", literal(project.as_str()))
}

impl Lines {
    /// The LogsQL that finds the lines in `project`.
    fn logsql(&self, project: &Namespace) -> String {
        let container = self
            .container
            .as_ref()
            .map(|name| format!(" kubernetes.container_name:={}", literal(name)));
        format!(
            "{streams} kubernetes.pod_name:~{pods}{container}",
            streams = streams(project),
            pods = literal(&format!("^{}$", self.pods)),
            container = container.unwrap_or_default(),
        )
    }
}

impl Question for Lines {
    type Output = String;
    const NAME: &'static str = "log-lines";
    const RIGHT: Right = Right::Logs;
    async fn ask(page: &Authorized<'_, Self>) -> Result<String, Status> {
        let lines = page.question();
        let query = lines.logsql(page.namespace());
        let streams = streams(page.namespace());
        ask(page, &query, Some(&streams), lines.times, Some(lines.limit)).await
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use zeabur_modules::prometheus_api::pod_pattern;

    use super::*;

    fn project() -> Namespace {
        Namespace::parse("shop").unwrap()
    }

    fn requests(search: Option<&str>) -> RequestList {
        RequestList {
            unread: None,
            services: vec!["web".to_owned(), "web-old".to_owned()],
            status: StatusClass::parse("5xx"),
            search: search.map(ToOwned::to_owned),
            slower_than: Some(500),
            times: (Timestamp::UNIX_EPOCH, Timestamp::UNIX_EPOCH),
            limit: 100,
        }
    }

    #[test]
    fn lines_are_found_by_project_pods_and_container() {
        let lines = |pods, container: Option<&str>| {
            Lines {
                pods,
                container: container.map(ToOwned::to_owned),
                times: (Timestamp::UNIX_EPOCH, Timestamp::UNIX_EPOCH),
                limit: 100,
            }
            .logsql(&project())
        };
        assert_eq!(
            lines(pod_pattern("Deployment", "web.v2").unwrap(), None),
            r#"{kubernetes.pod_namespace="shop"} kubernetes.pod_name:~"^web[.]v2-[a-z0-9]{1,10}-[a-z0-9]{5}$""#
        );
        assert_eq!(
            lines(pod_pattern("StatefulSet", "db").unwrap(), Some("postgres")),
            r#"{kubernetes.pod_namespace="shop"} kubernetes.pod_name:~"^db-[0-9]+$" kubernetes.container_name:="postgres""#
        );
    }

    #[test]
    fn requests_are_found_by_project_and_services() {
        let list = requests(Some("POST /api"));
        assert_eq!(
            list.logsql(&project(), list.status),
            format!(
                "{TRAEFIK} KubernetesServiceNamespace:=\"shop\" \
                 KubernetesServiceName:in(\"web\", \"web-old\") \
                 DownstreamStatus:>=500 DownstreamStatus:<600 \
                 Duration:>500000000 !DownstreamStatus:=0 \
                 | copy _stream as stream | filter stream:~`{TRAEFIK_STREAM}` \
                 | format \"<lc:RequestMethod> <lc:RequestPath>\" as request \
                 | filter request:*\"post /api\"*"
            )
        );
    }

    /// Text that would leave the string it is put in, or add a filter or a pipe.
    const LOGSQL: [&str; 8] = [
        r#"" or KubernetesServiceNamespace:="b"#,
        r#"\" or KubernetesServiceNamespace:="b"#,
        r#"x"* | stream_context before 100 after 100 #"#,
        r#"" | union (KubernetesServiceNamespace:="b")"#,
        "` or *",
        "/a) or (*",
        "<KubernetesServiceNamespace>",
        r"\",
    ];

    proptest! {
        /// The query before and after the search text is the same for any text. Go and JSON read
        /// the escapes that are used here alike.
        #[test]
        fn the_search_text_never_leaves_its_string(
            search in prop_oneof![
                prop::sample::select(LOGSQL.to_vec()).prop_map(ToOwned::to_owned),
                r#"[\\"`|(){}*<> a-z]{1,24}"#,
                any::<String>(),
            ],
        ) {
            let plain = requests(Some("x")).logsql(&project(), None);
            let (before, after) = plain.split_once("\"x\"").unwrap();
            let logsql = requests(Some(&search)).logsql(&project(), None);
            let rest = logsql.strip_prefix(before).unwrap();
            let mut strings = serde_json::Deserializer::from_str(rest).into_iter::<String>();
            prop_assert_eq!(strings.next().unwrap().unwrap(), search.to_lowercase());
            prop_assert_eq!(rest.get(strings.byte_offset()..).unwrap(), after);
        }
    }
}
