//! The requests Traefik sent to a namespace's Services, from its access log in VictoriaLogs.
//!
//! Traefik's lines are in Traefik's own namespace, and one Pod writes those of every project. So
//! the namespace filter of [`crate::logs`] does not reach them, and LogsQL from a person must not
//! either: `stream_context` returns the lines around a match, whichever project they belong to,
//! and VictoriaLogs' extra filters do not hold it back. This module therefore takes values, never
//! LogsQL, and writes the whole query itself ([`RequestsQuery::logsql`]).
//!
//! Who may read a project's logs may read its requests, so the right is the one of the logs.

use http::Method;
use k8s_openapi::jiff::Timestamp;

use crate::logs::{LogsLimits, positive, time};
use crate::namespace::{Namespace, is_dns_label};
use crate::reject::Reject;
use crate::rules::{Authorized, Backend, Scoped, Upstream};

/// The longest search text, in bytes.
pub const MAX_SEARCH: usize = 512;

/// Traefik's lines, as Zeabur Catalog installs Traefik and the collector labels them.
const TRAEFIK: &str = r#"{kubernetes.pod_namespace="traefik",kubernetes.container_name="traefik"}"#;

/// The whole stream of such a line, so that a line whose own fields add to its stream is left
/// out. The Request metrics component of Zeabur Catalog counts with the same expression.
const TRAEFIK_STREAM: &str = r#"^\{kubernetes\.container_name="traefik",kubernetes\.pod_name="[^"]*",kubernetes\.pod_namespace="traefik"\}$"#;

/// What the list needs of a line.
const FIELDS: &str = "StartUTC, Duration, DownstreamStatus, RequestMethod, RequestHost, \
                      RequestPath, RequestProtocol, ClientHost, RequestContentSize, \
                      DownstreamContentSize";

/// `VictoriaLogs`' query endpoint.
pub const QUERY_PATH: &str = "/select/logsql/query";

/// The requests in `VictoriaLogs`.
#[derive(Debug, Clone, Copy)]
pub struct Requests;

/// What is read of the matching requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    /// `/list`: the newest requests, one line each.
    List,
    /// `/statuses`: how many requests got each status code, one line per code.
    Statuses,
}

impl Endpoint {
    /// Its path, below [`Requests::PREFIX`].
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::List => "/list",
            Self::Statuses => "/statuses",
        }
    }
}

/// A class of status codes, `1xx` to `5xx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusClass(u8);

impl StatusClass {
    /// Reads `1xx` to `5xx`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.as_bytes() {
            [digit @ b'1'..=b'5', b'x', b'x'] => Some(Self(digit - b'0')),
            _ => None,
        }
    }
}

/// Which requests, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestsQuery {
    /// What to read of them.
    pub endpoint: Endpoint,
    /// The namespace of the Services.
    pub namespace: Namespace,
    /// The Services' names, at least one.
    pub services: Vec<String>,
    /// Only those answered with this class of status code.
    pub status: Option<StatusClass>,
    /// Only those whose method and path, as `POST /api/checkout`, contain this text in any case.
    pub search: Option<String>,
    /// Only those that took longer, in milliseconds. A WebSocket connection has no such time.
    pub slower_than: Option<u32>,
    /// The range's start.
    pub start: Option<Timestamp>,
    /// The range's end.
    pub end: Option<Timestamp>,
    /// How many requests.
    pub limit: Option<u32>,
}

impl RequestsQuery {
    /// The query string [`Requests::parse`] reads, without the namespace.
    #[must_use]
    pub fn parameters(&self) -> String {
        let mut query = form_urlencoded::Serializer::new(String::new());
        query.append_pair("services", &self.services.join(","));
        if let Some(StatusClass(digit)) = self.status {
            query.append_pair("status", &format!("{digit}xx"));
        }
        if let Some(search) = &self.search {
            query.append_pair("search", search);
        }
        let numbers = [("slowerThan", self.slower_than), ("limit", self.limit)];
        for (key, value) in numbers {
            if let Some(value) = value {
                query.append_pair(key, &value.to_string());
            }
        }
        for (key, value) in [("start", self.start), ("end", self.end)] {
            if let Some(value) = value {
                query.append_pair(key, &value.to_string());
            }
        }
        query.finish()
    }

    /// The LogsQL that finds the requests, and nothing else.
    #[must_use]
    pub fn logsql(&self) -> String {
        let services: Vec<String> = self.services.iter().map(|name| literal(name)).collect();
        let status = self.status.map(|StatusClass(digit)| {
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
        let answer = match self.endpoint {
            Endpoint::List => format!("fields _time, {FIELDS}"),
            Endpoint::Statuses => "stats by (DownstreamStatus) count() as requests".to_owned(),
        };
        format!(
            "{TRAEFIK} KubernetesServiceNamespace:={namespace} KubernetesServiceName:in({services})\
             {status}{slower_than} | copy _stream as stream | filter stream:~`{TRAEFIK_STREAM}`\
             {search} | {answer}",
            namespace = literal(self.namespace.as_str()),
            services = services.join(", "),
            status = status.unwrap_or_default(),
            slower_than = slower_than.unwrap_or_default(),
            search = search.unwrap_or_default(),
        )
    }
}

/// `text` as a LogsQL string, which reads as Go's: a quote and a backslash are escaped, and there
/// is no control character to escape.
///
/// <https://docs.victoriametrics.com/victorialogs/logsql/#string-literals>
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

impl Scoped for RequestsQuery {
    fn namespace(&self) -> &Namespace {
        &self.namespace
    }
}

impl Backend for Requests {
    const PREFIX: &'static str = "/requests/";
    const RESOURCE: &'static str = "logs";
    type Query = RequestsQuery;
    type Limits = LogsLimits;

    fn parse(method: &Method, path: &str, query: Option<&str>) -> Result<RequestsQuery, Reject> {
        if method != Method::GET {
            return Err(Reject::Method);
        }
        let endpoint = [Endpoint::List, Endpoint::Statuses]
            .into_iter()
            .find(|endpoint| path.strip_prefix("/requests") == Some(endpoint.path()))
            .ok_or(Reject::Path)?;
        let mut namespace = None;
        let mut services = None;
        let mut status = None;
        let mut search = None;
        let mut slower_than = None;
        let mut start = None;
        let mut end = None;
        let mut limit = None;
        for (key, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            let slot = match key.as_ref() {
                "namespace" => &mut namespace,
                "services" => &mut services,
                "status" => &mut status,
                "search" => &mut search,
                "slowerThan" => &mut slower_than,
                "start" => &mut start,
                "end" => &mut end,
                "limit" => &mut limit,
                _ => return Err(Reject::UnknownParameter),
            };
            if slot.replace(value.into_owned()).is_some() {
                return Err(Reject::Repeated);
            }
        }
        let namespace = Namespace::parse(&namespace.ok_or(Reject::MissingNamespace)?)?;
        let services: Vec<String> = services
            .ok_or(Reject::InvalidFilter)?
            .split(',')
            .map(ToOwned::to_owned)
            .collect();
        if !services.iter().all(|name| is_dns_label(name)) {
            return Err(Reject::InvalidFilter);
        }
        let status = status
            .map(|text| StatusClass::parse(&text).ok_or(Reject::InvalidFilter))
            .transpose()?;
        if search
            .as_ref()
            .is_some_and(|text| text.len() > MAX_SEARCH || text.chars().any(char::is_control))
        {
            return Err(Reject::InvalidFilter);
        }
        let search = search.filter(|text| !text.is_empty());
        let slower_than = slower_than
            .map(|text| positive(&text).ok_or(Reject::InvalidFilter))
            .transpose()?;
        let start = start.as_deref().map(time).transpose()?;
        let end = end.as_deref().map(time).transpose()?;
        let limit = limit
            .map(|text| positive(&text).ok_or(Reject::InvalidLimit))
            .transpose()?;
        Ok(RequestsQuery {
            endpoint,
            namespace,
            services,
            status,
            search,
            slower_than,
            start,
            end,
            limit,
        })
    }

    fn build(
        authorized: &Authorized<RequestsQuery>,
        limits: &LogsLimits,
        now: Timestamp,
    ) -> Result<Upstream, Reject> {
        let query = authorized.query();
        let (start, end) = limits.range(query.start, query.end, now)?;
        let mut params = vec![
            ("query", query.logsql()),
            ("start", start.to_string()),
            ("end", end.to_string()),
        ];
        if query.endpoint == Endpoint::List {
            params.push(("limit", limits.limit(query.limit)?.to_string()));
        }
        Ok(Upstream::new(QUERY_PATH, params))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::access::Grant;

    const PATH: &str = "/requests/list";

    fn parse(query: &str) -> Result<RequestsQuery, Reject> {
        Requests::parse(&Method::GET, PATH, Some(query))
    }

    fn now() -> Timestamp {
        "2026-12-25T12:00:00Z".parse().unwrap()
    }

    fn build(query: RequestsQuery, namespace: &str) -> Result<Upstream, Reject> {
        let grant = Grant::for_tests(namespace, Requests::RESOURCE);
        let authorized = Authorized::new::<Requests>(query, grant)?;
        Requests::build(&authorized, &LogsLimits::default(), now())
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

    #[test]
    fn attack_cases_are_refused() {
        for (query, reject) in [
            ("services=web", Reject::MissingNamespace),
            ("namespace=a&namespace=b&services=web", Reject::Repeated),
            ("namespace=a%22&services=web", Reject::InvalidNamespace),
            ("namespace=a,b&services=web", Reject::InvalidNamespace),
            ("namespace=a", Reject::InvalidFilter),
            ("namespace=a&services=", Reject::InvalidFilter),
            ("namespace=a&services=web,", Reject::InvalidFilter),
            ("namespace=a&services=*", Reject::InvalidFilter),
            ("namespace=a&services=web%22)", Reject::InvalidFilter),
            ("namespace=a&services=web&services=db", Reject::Repeated),
            ("namespace=a&services=web&query=*", Reject::UnknownParameter),
            (
                "namespace=a&services=web&extra_filters=x",
                Reject::UnknownParameter,
            ),
            (
                "namespace=a&services=web&AccountID=1",
                Reject::UnknownParameter,
            ),
            (
                "namespace=a&services=web&status=5xx+or+*",
                Reject::InvalidFilter,
            ),
            ("namespace=a&services=web&status=0xx", Reject::InvalidFilter),
            (
                "namespace=a&services=web&slowerThan=1s",
                Reject::InvalidFilter,
            ),
            (
                "namespace=a&services=web&search=a%0Ab",
                Reject::InvalidFilter,
            ),
            ("namespace=a&services=web&limit=0", Reject::InvalidLimit),
            ("namespace=a&services=web&start=1h", Reject::InvalidTime),
        ] {
            assert_eq!(parse(query), Err(reject), "{query}");
        }
        let long = format!(
            "namespace=a&services=web&search={}",
            "x".repeat(MAX_SEARCH + 1)
        );
        assert_eq!(parse(&long), Err(Reject::InvalidFilter));
    }

    #[test]
    fn only_get_on_the_two_paths_is_served() {
        let query = Some("namespace=a&services=web");
        assert_eq!(
            Requests::parse(&Method::POST, PATH, query),
            Err(Reject::Method)
        );
        for path in [
            "/requests/",
            "/requests/list/",
            "/requests//list",
            "/requests/../logs/select/logsql/query",
            "/requests/select/logsql/query",
            "/list",
        ] {
            assert_eq!(
                Requests::parse(&Method::GET, path, query),
                Err(Reject::Path),
                "{path}"
            );
        }
    }

    #[test]
    fn requests_require_a_limit_within_the_configured_maximum() {
        let query = parse("namespace=shop&services=web&limit=100").unwrap();
        let authorized =
            Authorized::new::<Requests>(query, Grant::for_tests("shop", Requests::RESOURCE))
                .unwrap();
        let limits = LogsLimits {
            max_limit: 50,
            ..LogsLimits::default()
        };
        assert_eq!(
            Requests::build(&authorized, &limits, now())
                .unwrap_err()
                .status(),
            http::StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn the_query_names_the_namespace_and_the_services() {
        let query = parse(
            "namespace=shop&services=web,web-old&status=5xx&search=POST+/api&slowerThan=500\
             &start=2026-12-25T11:00:00Z&limit=1000",
        )
        .unwrap();
        assert_eq!(
            build(query, "shop").unwrap().params(),
            [
                (
                    "query",
                    format!(
                        "{TRAEFIK} KubernetesServiceNamespace:=\"shop\" \
                         KubernetesServiceName:in(\"web\", \"web-old\") \
                         DownstreamStatus:>=500 DownstreamStatus:<600 \
                         Duration:>500000000 !DownstreamStatus:=0 \
                         | copy _stream as stream | filter stream:~`{TRAEFIK_STREAM}` \
                         | format \"<lc:RequestMethod> <lc:RequestPath>\" as request \
                         | filter request:*\"post /api\"* | fields _time, {FIELDS}"
                    )
                ),
                ("start", "2026-12-25T11:00:00Z".to_owned()),
                ("end", "2026-12-25T12:00:00Z".to_owned()),
                ("limit", "1000".to_owned()),
            ]
        );
    }

    #[test]
    fn statuses_are_counted_over_the_whole_range() {
        let query = Requests::parse(
            &Method::GET,
            "/requests/statuses",
            Some("namespace=shop&services=web&limit=3"),
        )
        .unwrap();
        let upstream = build(query, "shop").unwrap();
        let keys: Vec<_> = upstream.params().iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, ["query", "start", "end"]);
        assert!(
            upstream.params()[0]
                .1
                .ends_with("| stats by (DownstreamStatus) count() as requests")
        );
    }

    #[test]
    fn a_grant_for_another_namespace_authorizes_nothing() {
        let query = parse("namespace=a&services=web").unwrap();
        assert_eq!(build(query, "b"), Err(Reject::Forbidden));
    }

    /// The text the literal at the start of `logsql` holds and what follows it, read as Go reads
    /// a double-quoted string.
    fn read_literal(logsql: &str) -> (String, &str) {
        let mut text = String::new();
        let mut chars = logsql.strip_prefix('"').unwrap().char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => return (text, logsql.get(at + 2..).unwrap()),
                '\\' => text.push(chars.next().unwrap().1),
                _ => text.push(c),
            }
        }
        panic!("the string does not end: {logsql}");
    }

    proptest! {
        /// Whatever the search text, it stays one string: the query before and after it is the
        /// same as for any other text.
        #[test]
        fn the_search_text_never_leaves_its_string(
            search in prop_oneof![
                prop::sample::select(LOGSQL.to_vec()).prop_map(ToOwned::to_owned),
                r#"[\\"`|(){}*<> a-z]{1,24}"#,
                any::<String>(),
            ],
        ) {
            let query = RequestsQuery { search: Some(search.clone()), ..parse("namespace=a&services=web").unwrap() };
            let encoded = format!("namespace=a&{}", query.parameters());
            let Ok(parsed) = parse(&encoded) else {
                prop_assert!(search.len() > MAX_SEARCH || search.chars().any(char::is_control));
                return Ok(());
            };
            if search.is_empty() {
                prop_assert_eq!(parsed.search, None);
                return Ok(());
            }
            prop_assert_eq!(&parsed, &query);
            let logsql = parsed.logsql();
            let plain = RequestsQuery { search: Some("x".to_owned()), ..query }.logsql();
            let (before, after) = plain.split_once("\"x\"").unwrap();
            let rest = logsql.strip_prefix(before).unwrap();
            let (text, rest) = read_literal(rest);
            prop_assert_eq!(text, search.to_lowercase());
            prop_assert_eq!(rest, after);
        }
    }
}
