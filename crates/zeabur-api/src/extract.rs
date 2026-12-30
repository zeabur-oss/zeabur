//! axum's `Json`, `Path` and `WebSocketUpgrade`, refusing as a [`Problem`] like every other
//! answer.
//!
//! A refusal says where the request is wrong and why. It leaves out the value sent, which may be a
//! secret, and a list of every variant of a type.
//!
//! # Origin of a WebSocket
//!
//! A WebSocket handshake is a `GET`, which the browser sends with the person's cookies from any
//! page, and the same-origin policy does not cover a WebSocket: the server must check the `Origin`
//! header itself [rfc6455] (§10.2). [`WebSocketUpgrade`] refuses the handshake unless `Origin`
//! names this server and, when the browser sends it, `Sec-Fetch-Site` is `same-origin`
//! [fetch-metadata]. "This server" is the configured public origin
//! ([`ClusterAccess::public_origin`](crate::access::ClusterAccess::public_origin)) in the
//! in-cluster server; locally, where no public URL is configured, it is scheme `http` or `https`
//! with the authority equal to `Host`. A request without `Origin` is refused: browsers always send
//! it on a WebSocket handshake [rfc6455] (§4.1).
//!
//! # References
//!
//! - [rfc6455] I. Fette and A. Melnikov, "The WebSocket Protocol," RFC 6455, IETF, Dec. 2011. <https://www.rfc-editor.org/rfc/rfc6455>
//! - [fetch-metadata] W3C, "Fetch Metadata Request Headers," Working Draft. <https://www.w3.org/TR/fetch-metadata/>
//!
//! [rfc6455]: https://www.rfc-editor.org/rfc/rfc6455
//! [fetch-metadata]: https://www.w3.org/TR/fetch-metadata/

use std::error::Error as _;

use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{FromRef, FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zeabur_core::guard::{self, Origins};
use zeabur_core::problem::{Kind, Problem};

use crate::ApiError;
use crate::handlers::AppState;

/// The largest message the browser may send over a WebSocket; more than this comes in several.
const MAX_MESSAGE: usize = 64 * 1024;

/// A request body as JSON, or a JSON answer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Json<T>(pub T);

/// The path parameters.
#[derive(Debug, Clone, Copy, Default)]
pub struct Path<T>(pub T);

/// A request from a page of this server to open a WebSocket; `.0` is axum's, to answer it. A
/// handler takes it first, so that another page is refused before anything else.
#[derive(Debug)]
pub struct WebSocketUpgrade(pub axum::extract::ws::WebSocketUpgrade);

fn bad_request(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

/// The first error of type `E` behind `rejection`.
fn behind<E: std::error::Error + 'static>(rejection: &JsonRejection) -> Option<&E> {
    let mut source = rejection.source();
    while let Some(error) = source {
        if let Some(found) = error.downcast_ref() {
            return Some(found);
        }
        source = error.source();
    }
    None
}

/// Why serde did not take a value, without the value.
fn reason(error: &serde_json::Error) -> String {
    let text = error.to_string();
    // An error inside a tagged enum has no position.
    let text = match text.rsplit_once(" at line ") {
        Some((reason, _)) if error.line() > 0 => reason,
        Some(_) | None => text.as_str(),
    };
    let sent = ["invalid type: ", "invalid value: "]
        .iter()
        .find_map(|kind| text.split_once(kind));
    if let Some((before, sent)) = sent {
        let expected = sent.rsplit_once(", expected ");
        return expected.map_or_else(
            || format!("{before}wrong value"),
            |(_, expected)| format!("{before}expected {expected}"),
        );
    }
    match text.split_once(", expected one of") {
        Some((variant, _)) if variant.starts_with("unknown variant") => variant.to_owned(),
        Some(_) | None => text.to_owned(),
    }
}

fn json_refusal(rejection: &JsonRejection) -> ApiError {
    match rejection {
        JsonRejection::MissingJsonContentType(_) => bad_request(
            "Send the request body as JSON, with `Content-Type: application/json`.".to_owned(),
        ),
        JsonRejection::JsonDataError(_) => {
            let error = behind::<serde_path_to_error::Error<serde_json::Error>>(rejection);
            bad_request(
                match error.map(|e| (e.path().to_string(), reason(e.inner()))) {
                    None => "The request body is not what this request takes.".to_owned(),
                    Some((path, reason)) if path == "." => {
                        format!("The request body is not what this request takes: {reason}.")
                    }
                    Some((path, reason)) => {
                        format!("The request body has a wrong value at `{path}`: {reason}.")
                    }
                },
            )
        }
        JsonRejection::JsonSyntaxError(_) => {
            // Trailing characters come as serde_json's own error, the rest wrapped with a path.
            let position = behind::<serde_path_to_error::Error<serde_json::Error>>(rejection)
                .map(serde_path_to_error::Error::inner)
                .or_else(|| behind::<serde_json::Error>(rejection))
                .map(|e| (e.line(), e.column()));
            bad_request(match position {
                Some((line, column)) => {
                    format!("The request body is not valid JSON at line {line}, column {column}.")
                }
                None => "The request body is not valid JSON.".to_owned(),
            })
        }
        JsonRejection::BytesRejection(_) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            bad_request("The request body is too large.".to_owned())
        }
        JsonRejection::BytesRejection(_) | _ => {
            bad_request("Zeabur couldn't read the request body.".to_owned())
        }
    }
}

impl<S, T> FromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        match axum::Json::<T>::from_request(request, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(json_refusal(&rejection)),
        }
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

impl<S, T> FromRequestParts<S> for Path<T>
where
    S: Send + Sync,
    T: DeserializeOwned + Send,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        match axum::extract::Path::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Path(value)) => Ok(Self(value)),
            Err(rejection) => Err(bad_request(PathRejection::body_text(&rejection))),
        }
    }
}

/// Whether the handshake comes from a page of this server, `public` when one is configured (see
/// the module documentation), with [`guard::websocket_allowed`].
fn same_origin(headers: &HeaderMap, public: Option<&str>) -> bool {
    let origins = public.map_or_else(
        || {
            headers
                .get(header::HOST)
                .and_then(|host| host.to_str().ok())
                .map(|host| Origins::new([format!("http://{host}"), format!("https://{host}")]))
        },
        |public| Some(Origins::new([public.to_owned()])),
    );
    origins.is_some_and(|origins| guard::websocket_allowed(&origins, headers))
}

impl<S> FromRequestParts<S> for WebSocketUpgrade
where
    S: Send + Sync,
    AppState: FromRef<S>,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        if !same_origin(
            &parts.headers,
            AppState::from_ref(state).access.public_origin(),
        ) {
            return Err(ApiError::from(Problem::new(
                Kind::Forbidden,
                "Only the Zeabur page itself can open a WebSocket.",
            )));
        }
        match axum::extract::ws::WebSocketUpgrade::from_request_parts(parts, state).await {
            Ok(upgrade) => Ok(Self(upgrade.max_message_size(MAX_MESSAGE))),
            Err(rejection) => Err(bad_request(format!(
                "Open this address as a WebSocket: {}.",
                WebSocketUpgradeRejection::body_text(&rejection)
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::HeaderValue;
    use axum::http::header::CONTENT_TYPE;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase", tag = "op")]
    enum Change {
        Create,
        Delete {
            #[expect(dead_code, reason = "only parsed")]
            token: String,
        },
    }

    #[derive(Debug, Deserialize)]
    struct Body_ {
        #[expect(dead_code, reason = "only parsed")]
        changes: Vec<Change>,
    }

    async fn refusal(content_type: Option<&str>, body: &str) -> Problem {
        let mut request = Request::builder().method("POST").uri("/");
        if let Some(value) = content_type {
            request = request.header(CONTENT_TYPE, value);
        }
        let request = request.body(Body::from(body.to_owned())).unwrap();
        *Json::<Body_>::from_request(request, &())
            .await
            .unwrap_err()
            .0
    }

    #[tokio::test]
    async fn a_wrong_value_names_the_field_and_the_reason() {
        for (change, detail) in [
            (
                json!({"op": "creatSe"}),
                "`changes[0].op`: unknown variant `creatSe`, expected `create` or `delete`.",
            ),
            (
                json!({"op": "delete"}),
                "`changes[0]`: missing field `token`.",
            ),
        ] {
            let body = json!({"changes": [change]}).to_string();
            let problem = refusal(Some("application/json"), &body).await;
            assert_eq!(problem.kind, Kind::BadRequest);
            assert_eq!(
                problem.detail,
                format!("The request body has a wrong value at {detail}")
            );
        }
    }

    #[test]
    fn the_reason_leaves_out_the_value_sent() {
        for (sent, expected) in [
            (json!("s3cret, expected\", at line 1"), "expected u16"),
            (json!(-7), "expected u16"),
        ] {
            let error = serde_json::from_value::<u16>(sent).unwrap_err();
            assert_eq!(reason(&error), expected);
        }
    }

    #[tokio::test]
    async fn broken_json_names_the_position() {
        // Trailing garbage after a valid document is the case.
        let problem = refusal(Some("application/json"), r#"{"changes":[]} x"#).await;
        assert_eq!(
            problem.detail,
            "The request body is not valid JSON at line 1, column 16."
        );
    }

    #[tokio::test]
    async fn a_body_without_the_json_type_is_refused_as_a_problem() {
        let problem = refusal(None, "{}").await;
        assert_eq!(problem.kind, Kind::BadRequest);
        assert!(
            problem.detail.contains("application/json"),
            "{}",
            problem.detail
        );
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| {
                (
                    header::HeaderName::from_static(name),
                    HeaderValue::from_static(value),
                )
            })
            .collect()
    }

    #[test]
    fn only_a_page_of_this_server_may_open_a_websocket() {
        let host = ("host", "zeabur.example:8443");
        for (origin, site, allowed) in [
            ("https://zeabur.example:8443", None, true),
            ("http://zeabur.example:8443", Some("same-origin"), true),
            ("https://ZEABUR.example:8443", None, true),
            ("https://zeabur.example:8443", Some("same-site"), false),
            ("https://zeabur.example:8443", Some("cross-site"), false),
            ("https://attacker.example", None, false),
            ("https://zeabur.example", None, false),
            ("https://zeabur.example:8443.attacker.example", None, false),
            ("null", None, false),
            ("ws://zeabur.example:8443", None, false),
        ] {
            let mut pairs = vec![host, ("origin", origin)];
            pairs.extend(site.map(|s| ("sec-fetch-site", s)));
            assert_eq!(
                same_origin(&headers(&pairs), None),
                allowed,
                "{origin} {site:?}"
            );
        }
        assert!(!same_origin(&headers(&[host]), None));
        assert!(!same_origin(
            &headers(&[("origin", "https://zeabur.example:8443")]),
            None
        ));
    }

    /// With a public URL, `Origin` must be exactly its origin, whatever `Host` says: a proxy may
    /// rewrite `Host`, and a plain `http` page of the same host is another origin.
    #[test]
    fn with_a_public_url_only_its_pages_may_open_a_websocket() {
        let public = Some("https://zeabur.example.com");
        for (origin, host, site, allowed) in [
            (
                "https://zeabur.example.com",
                "zeabur.example.com",
                None,
                true,
            ),
            (
                "https://zeabur.example.com",
                "zeabur.zeabur.svc",
                Some("same-origin"),
                true,
            ),
            (
                "https://ZEABUR.example.com",
                "zeabur.example.com",
                None,
                true,
            ),
            (
                "http://zeabur.example.com",
                "zeabur.example.com",
                None,
                false,
            ),
            (
                "https://zeabur.example.com:8443",
                "zeabur.example.com:8443",
                None,
                false,
            ),
            ("https://attacker.example", "attacker.example", None, false),
            (
                "https://zeabur.example.com",
                "zeabur.example.com",
                Some("same-site"),
                false,
            ),
            ("null", "zeabur.example.com", None, false),
        ] {
            let mut pairs = vec![("host", host), ("origin", origin)];
            pairs.extend(site.map(|s| ("sec-fetch-site", s)));
            assert_eq!(
                same_origin(&headers(&pairs), public),
                allowed,
                "{origin} {host} {site:?}"
            );
        }
        assert!(!same_origin(
            &headers(&[("host", "zeabur.example.com")]),
            public
        ));
    }
}
