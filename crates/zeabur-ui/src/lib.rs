#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

use std::io::Read as _;
use std::sync::OnceLock;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::response::Response;
use axum::routing::any;

#[cfg(feature = "interface")]
mod embedded {
    use super::{Asset, Decoded, EmbeddedKind};
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

#[cfg(feature = "interface")]
pub use embedded::KIND;

/// Content Security Policy for the interface's HTML.
///
/// Scripts and fonts come from this origin only, nothing may frame the page, and scripts may not
/// write HTML strings into the DOM (Trusted Types with no policy). The build emits no inline
/// script, which `scripts/build-ui.sh` checks.
///
/// Styles also allow `'unsafe-inline'`, as Sonner inserts a style sheet at run time with no nonce
/// option ([sonner#449]) and CodeMirror inserts its theme's rules; `style-src` governs `<style>`
/// elements [mdn-style-src]. `connect-src` also allows any `https:` origin, for a service page's
/// `no-cors` check that its public domain answers.
///
/// [sonner#449]: https://github.com/emilkowalski/sonner/issues/449
/// [mdn-style-src]: https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/style-src
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data:; font-src 'self'; connect-src 'self' https:; manifest-src 'self'; base-uri 'none'; \
form-action 'self'; frame-ancestors 'none'; require-trusted-types-for 'script'; \
trusted-types 'none'";

/// `Cache-Control` for files whose name carries their content hash.
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// `Cache-Control` for everything else, `index.html` in particular: the browser may keep a copy
/// but must revalidate it (with `If-None-Match`) before every use.
const REVALIDATE: &str = "no-cache";

/// Buffer of the brotli decoder.
const DECODE_BUFFER: usize = 16 * 1024;

/// What this binary embeds.
#[cfg(feature = "interface")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddedKind {
    /// The built interface from `ZEABUR_UI_DIST`.
    Dist,
    /// The one-page placeholder of a debug build without `ZEABUR_UI_DIST`.
    Placeholder,
}

/// One embedded file and its precompressed encodings.
#[derive(Debug)]
pub struct Asset {
    /// Path relative to the site root, without a leading `/`.
    pub path: &'static str,
    /// Value of `Content-Type`.
    pub content_type: &'static str,
    /// Strong entity tag of the unencoded file, quotes included.
    pub etag: &'static str,
    /// Whether the file name carries a content hash, so the response can be cached forever.
    pub immutable: bool,
    /// Length of the file itself, in bytes.
    pub len: u64,
    /// The file itself; absent when only its brotli encoding is embedded.
    pub identity: Option<&'static [u8]>,
    /// Its brotli encoding, when smaller.
    pub brotli: Option<&'static [u8]>,
    /// The file decoded from `brotli`, once a client without brotli asked for it.
    pub decoded: Decoded,
}

/// The decoded copy of a brotli-only file: made on the first request that needs it, then kept.
#[derive(Debug)]
pub struct Decoded(OnceLock<Option<Bytes>>);

impl Decoded {
    /// No decoded copy yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }

    /// The decoded file, or `None` when `brotli` does not decode. Concurrent first requests wait
    /// for one decode.
    fn get(&self, brotli: &[u8], len: u64) -> Option<Bytes> {
        self.0
            .get_or_init(|| {
                let mut file = Vec::with_capacity(usize::try_from(len).unwrap_or_default());
                brotli_decompressor::Decompressor::new(brotli, DECODE_BUFFER)
                    .read_to_end(&mut file)
                    .ok()?;
                Some(file.into())
            })
            .clone()
    }
}

impl Default for Decoded {
    fn default() -> Self {
        Self::new()
    }
}

/// The embedded files.
#[cfg(feature = "interface")]
#[must_use]
pub fn assets() -> &'static [Asset] {
    &embedded::ASSETS
}

/// A router that serves `assets` for every path it receives, with `csp` as the HTML's
/// `Content-Security-Policy`: [`CSP`] for Zeabur's interface ([`assets`]).
///
/// Mount it as the fallback of the application router, after the API routes.
pub fn router_for(assets: &'static [Asset], csp: &'static str) -> Router {
    Router::new().fallback(move |request: Request<Body>| async move {
        respond(
            assets,
            csp,
            request.method(),
            request.uri().path(),
            request.headers(),
        )
    })
}

/// [`router_for`] with [`CSP`], except the page at `path`, whose forms may also go to `origin`, a
/// bare `https://host[:port]` (the one page that posts to another site). Without `origin`, that
/// page gets [`CSP`] too.
pub fn router_with_form_page(
    assets: &'static [Asset],
    path: &'static str,
    origin: Option<&str>,
) -> Router {
    let router = router_for(assets, CSP);
    let Some(csp) = origin.and_then(csp_with_form_action) else {
        return router;
    };
    router.route(
        path,
        any(move |request: Request<Body>| async move {
            respond_with(
                assets,
                csp,
                request.method(),
                request.uri().path(),
                request.headers(),
            )
        }),
    )
}

fn csp_with_form_action(origin: &str) -> Option<HeaderValue> {
    HeaderValue::from_str(&CSP.replace(
        "form-action 'self';",
        &format!("form-action 'self' {origin};"),
    ))
    .ok()
}

/// Whether `path` is a page of the interface: a client-side route answered with `index.html`,
/// not a file, an API path or a missing build output.
#[cfg(feature = "interface")]
#[must_use]
pub fn is_page(path: &str) -> bool {
    is_page_in(assets(), path)
}

/// [`is_page`] for `assets`.
#[must_use]
pub fn is_page_in(assets: &[Asset], path: &str) -> bool {
    let path = path.trim_start_matches('/');
    if path == "api" || path.starts_with("api/") || path.starts_with("assets/") {
        return false;
    }
    path.is_empty() || path == "index.html" || !assets.iter().any(|a| a.path == path)
}

/// Answers one request for a file of the interface.
///
/// - Paths under `/api` are never the interface: an unknown API path is a `404`, not a page.
/// - A known file is served as is. An unknown path is a client-side route, answered with
///   `index.html` (the single-page fallback), except under `assets/`: those names are generated by
///   the build, and an HTML page in place of a missing script would only hide the error.
/// - Brotli when `Accept-Encoding` allows it and the file has an encoding; otherwise the file
///   itself, decoded when only the encoding is embedded.
/// - HTML gets `csp` as its `Content-Security-Policy`.
#[must_use]
pub fn respond(
    assets: &[Asset],
    csp: &'static str,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> Response {
    respond_with(assets, HeaderValue::from_static(csp), method, path, headers)
}

fn respond_with(
    assets: &[Asset],
    csp: HeaderValue,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return status(StatusCode::METHOD_NOT_ALLOWED, |h| {
            h.insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
        });
    }
    let path = path.trim_start_matches('/');
    if path == "api" || path.starts_with("api/") {
        return not_found();
    }
    let wanted = if path.is_empty() { "index.html" } else { path };
    let asset = match assets.iter().find(|a| a.path == wanted) {
        Some(asset) => asset,
        None if wanted.starts_with("assets/") => return not_found(),
        None => match assets.iter().find(|a| a.path == "index.html") {
            Some(index) => index,
            None => return not_found(),
        },
    };
    let encoding = negotiate(asset, headers);
    let etag = etag(asset, encoding);
    let not_modified = if_none_match(headers, &etag);
    let length = match (encoding, asset.brotli) {
        (Coding::Brotli, Some(stored)) => stored.len() as u64,
        _ => asset.len,
    };

    let mut response = if not_modified || method == Method::HEAD {
        Response::new(Body::empty())
    } else {
        match body(asset, encoding) {
            Some(body) => Response::new(body),
            None => return status(StatusCode::INTERNAL_SERVER_ERROR, |_| {}),
        }
    };
    if not_modified {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
    }
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.content_type),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if asset.immutable {
            IMMUTABLE
        } else {
            REVALIDATE
        }),
    );
    if let Ok(value) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, value);
    }
    if asset.brotli.is_some() {
        h.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    if let Some(coding) = encoding.token() {
        h.insert(header::CONTENT_ENCODING, HeaderValue::from_static(coding));
    }
    if method == Method::HEAD && !not_modified {
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    harden(
        h,
        asset.content_type.starts_with("text/html").then_some(csp),
    );
    response
}

/// A content coding the server can send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coding {
    Identity,
    Brotli,
}

impl Coding {
    const fn token(self) -> Option<&'static str> {
        match self {
            Self::Identity => None,
            Self::Brotli => Some("br"),
        }
    }
}

fn negotiate(asset: &Asset, headers: &HeaderMap) -> Coding {
    let accept = headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(",");
    if asset.brotli.is_some() && accepts(&accept, "br") {
        return Coding::Brotli;
    }
    Coding::Identity
}

/// The bytes of the chosen representation: stored as they are, or the brotli encoding decoded
/// once and kept; `None` when it does not decode.
fn body(asset: &Asset, encoding: Coding) -> Option<Body> {
    Some(match (encoding, asset.identity, asset.brotli) {
        (Coding::Brotli, _, Some(stored)) => Body::from(stored),
        (_, Some(file), _) => Body::from(file),
        (_, None, Some(stored)) => Body::from(asset.decoded.get(stored, asset.len)?),
        (_, None, None) => Body::empty(),
    })
}

/// Whether `Accept-Encoding` allows `coding`: listed (or matched by `*`) with a non-zero weight.
fn accepts(accept: &str, coding: &str) -> bool {
    let mut wildcard = None;
    for item in accept.split(',') {
        let mut parts = item.split(';').map(str::trim);
        let name = parts.next().unwrap_or_default();
        let allowed = parts
            .filter_map(|p| p.strip_prefix("q=").or_else(|| p.strip_prefix("Q=")))
            .all(|q| q.parse::<f32>().is_ok_and(|q| q > 0.0));
        if name.eq_ignore_ascii_case(coding) {
            return allowed;
        }
        if name == "*" {
            wildcard = Some(allowed);
        }
    }
    wildcard.unwrap_or(false)
}

/// Each encoding is a different representation, so it gets its own strong entity tag.
fn etag(asset: &Asset, coding: Coding) -> String {
    let base = asset.etag.trim_matches('"');
    coding.token().map_or_else(
        || format!("\"{base}\""),
        |token| format!("\"{base}-{token}\""),
    )
}

/// `If-None-Match` with the weak comparison it requires: a match on any listed tag, ignoring a
/// `W/` prefix, or `*`.
fn if_none_match(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.trim_start_matches("W/") == etag)
}

/// `csp` is the policy of an HTML page, `None` for other files.
fn harden(headers: &mut HeaderMap, csp: Option<HeaderValue>) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    if let Some(csp) = csp {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp);
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        headers.insert(
            header::HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        );
        headers.insert(
            header::HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
        );
    }
}

fn not_found() -> Response {
    let mut response = status(StatusCode::NOT_FOUND, |_| {});
    // A fixed problem body; this crate has no serde.
    *response.body_mut() = Body::from(r#"{"type":"about:blank","title":"Not Found","status":404}"#);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    response
}

fn status(code: StatusCode, headers: impl FnOnce(&mut HeaderMap)) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = code;
    headers(response.headers_mut());
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use tower::ServiceExt as _;

    use super::*;

    static TEST_ASSETS: [Asset; 5] = [
        Asset {
            path: "index.html",
            content_type: "text/html; charset=utf-8",
            etag: "\"aaaa\"",
            immutable: false,
            len: 18,
            identity: Some(b"<html>index</html>"),
            brotli: Some(b"BR-INDEX"),
            decoded: Decoded::new(),
        },
        Asset {
            path: "assets/index-3f2a.js",
            content_type: "text/javascript; charset=utf-8",
            etag: "\"bbbb\"",
            immutable: true,
            len: 14,
            identity: None,
            brotli: Some(SCRIPT_BR),
            decoded: Decoded::new(),
        },
        Asset {
            path: "assets/big-9c1d.js",
            content_type: "text/javascript; charset=utf-8",
            etag: "\"cccc\"",
            immutable: true,
            len: 65536,
            identity: None,
            brotli: Some(BIG_BR),
            decoded: Decoded::new(),
        },
        Asset {
            path: "assets/shared-5e6f.js",
            content_type: "text/javascript; charset=utf-8",
            etag: "\"eeee\"",
            immutable: true,
            len: 14,
            identity: None,
            brotli: Some(SCRIPT_BR),
            decoded: Decoded::new(),
        },
        Asset {
            path: "assets/font-77ab.woff2",
            content_type: "font/woff2",
            etag: "\"dddd\"",
            immutable: true,
            len: 4,
            identity: Some(b"wOF2"),
            brotli: None,
            decoded: Decoded::new(),
        },
    ];

    const SCRIPT_BR: &[u8] = &[
        0x8B, 0x06, 0x80, 0x63, 0x6F, 0x6E, 0x73, 0x6F, 0x6C, 0x65, 0x2E, 0x6C, 0x6F, 0x67, 0x28,
        0x31, 0x29, 0x03,
    ];
    /// `0123456789abcdef` repeated to 65,536 bytes.
    const BIG_BR: &[u8] = &[
        0x1B, 0xFF, 0xFF, 0xF8, 0xE5, 0xC1, 0x31, 0xD4, 0x66, 0x0D, 0x3F, 0x1E, 0x8C, 0x01, 0x54,
        0xBD, 0x07, 0x00, 0x24, 0x16, 0x35, 0x8F, 0xAC, 0x9E, 0xBD, 0x07,
    ];

    fn get(path: &str, headers: &[(&'static str, &'static str)]) -> Response {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(*name, HeaderValue::from_static(value));
        }
        respond(&TEST_ASSETS, CSP, &Method::GET, path, &map)
    }

    async fn body(response: Response) -> Vec<u8> {
        to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec()
    }

    fn header<'a>(response: &'a Response, name: &str) -> Option<&'a str> {
        response.headers().get(name).and_then(|v| v.to_str().ok())
    }

    #[tokio::test]
    async fn index_is_revalidated_and_hardened() {
        let response = get("/", &[]);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(header(&response, "cache-control"), Some("no-cache"));
        assert_eq!(header(&response, "etag"), Some("\"aaaa\""));
        assert_eq!(header(&response, "content-security-policy"), Some(CSP));
        let csp = header(&response, "content-security-policy").unwrap_or_default();
        assert!(csp.contains("; script-src 'self';"), "{csp}");
        assert!(csp.contains("; style-src 'self' 'unsafe-inline';"), "{csp}");
        assert!(csp.contains("; connect-src 'self' https:;"), "{csp}");
        assert_eq!(header(&response, "vary"), Some("accept-encoding"));
        assert_eq!(body(response).await, b"<html>index</html>");
    }

    #[test]
    fn hashed_files_are_immutable_and_not_hardened_as_html() {
        let response = get("/assets/index-3f2a.js", &[]);
        assert_eq!(
            header(&response, "cache-control"),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(header(&response, "content-security-policy"), None);
        assert_eq!(header(&response, "x-content-type-options"), Some("nosniff"));
    }

    #[tokio::test]
    async fn client_routes_fall_back_to_index() {
        let response = get("/projects/demo/services/web", &[]);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response).await, b"<html>index</html>");
    }

    /// Every problem's `type` leads to a page of the interface, which explains it.
    #[tokio::test]
    async fn every_problem_type_is_a_page() {
        for kind in zeabur_core::problem::Kind::ALL {
            let response = get(kind.type_uri(), &[]);
            assert_eq!(response.status(), StatusCode::OK, "{kind:?}");
            assert_eq!(body(response).await, b"<html>index</html>", "{kind:?}");
        }
    }

    #[test]
    fn missing_build_outputs_and_api_paths_are_not_found() {
        for path in ["/assets/gone-1234.js", "/api", "/api/v1/nothing"] {
            let response = get(path, &[]);
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert_eq!(
                header(&response, "content-type"),
                Some("application/problem+json")
            );
        }
    }

    #[test]
    fn pages_are_routes_not_files() {
        for path in ["/", "/index.html", "/projects/demo", "//elsewhere.example/"] {
            assert!(is_page_in(&TEST_ASSETS, path), "{path}");
        }
        for path in [
            "/assets/index-3f2a.js",
            "/assets/gone-1234.js",
            "/api",
            "/api/v1/x",
        ] {
            assert!(!is_page_in(&TEST_ASSETS, path), "{path}");
        }
    }

    #[tokio::test]
    async fn brotli_when_accepted_else_the_file_itself() {
        let response = get("/", &[("accept-encoding", "gzip, deflate, br")]);
        assert_eq!(header(&response, "content-encoding"), Some("br"));
        assert_eq!(header(&response, "etag"), Some("\"aaaa-br\""));
        assert_eq!(body(response).await, b"BR-INDEX");

        let response = get("/", &[("accept-encoding", "br;q=0, gzip")]);
        assert_eq!(header(&response, "content-encoding"), None);
        assert_eq!(header(&response, "etag"), Some("\"aaaa\""));
        assert_eq!(body(response).await, b"<html>index</html>");

        let response = get("/assets/font-77ab.woff2", &[("accept-encoding", "br")]);
        assert_eq!(header(&response, "content-encoding"), None);
        assert_eq!(header(&response, "vary"), None);
        assert_eq!(body(response).await, b"wOF2");

        let response = get("/", &[("accept-encoding", "*;q=0")]);
        assert_eq!(header(&response, "content-encoding"), None);
    }

    #[tokio::test]
    async fn stored_brotli_is_sent_as_it_is() {
        let response = get("/assets/index-3f2a.js", &[("accept-encoding", "gzip, br")]);
        assert_eq!(header(&response, "content-encoding"), Some("br"));
        assert_eq!(header(&response, "etag"), Some("\"bbbb-br\""));
        assert_eq!(body(response).await, SCRIPT_BR);
    }

    #[tokio::test]
    async fn brotli_only_files_are_decoded_for_clients_without_br() {
        for headers in [
            &[][..],
            &[("accept-encoding", "gzip")],
            &[("accept-encoding", "br;q=0")],
        ] {
            let response = get("/assets/index-3f2a.js", headers);
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(header(&response, "content-encoding"), None);
            assert_eq!(header(&response, "etag"), Some("\"bbbb\""));
            assert_eq!(header(&response, "vary"), Some("accept-encoding"));
            assert_eq!(header(&response, "content-length"), None);
            assert_eq!(
                header(&response, "content-type"),
                Some("text/javascript; charset=utf-8")
            );
            assert_eq!(
                header(&response, "cache-control"),
                Some("public, max-age=31536000, immutable")
            );
            assert_eq!(body(response).await, b"console.log(1)");
        }

        let decoded = body(get("/assets/big-9c1d.js", &[])).await;
        assert_eq!(decoded, "0123456789abcdef".repeat(4096).as_bytes());
    }

    #[tokio::test]
    async fn a_brotli_only_file_is_decoded_once_and_kept() {
        let decoded = &TEST_ASSETS[3].decoded.0;
        assert!(decoded.get().is_none());

        assert_eq!(
            body(get("/assets/shared-5e6f.js", &[])).await,
            b"console.log(1)"
        );
        let kept = decoded.get().cloned().flatten().unwrap();
        assert_eq!(
            body(get("/assets/shared-5e6f.js", &[])).await,
            b"console.log(1)"
        );
        assert_eq!(
            decoded.get().cloned().flatten().unwrap().as_ptr(),
            kept.as_ptr()
        );
    }

    #[test]
    fn a_corrupt_encoding_is_a_server_error() {
        static CORRUPT: Asset = Asset {
            path: "assets/corrupt-0000.js",
            content_type: "text/javascript; charset=utf-8",
            etag: "\"ffff\"",
            immutable: true,
            len: 14,
            identity: None,
            brotli: Some(b"not brotli"),
            decoded: Decoded::new(),
        };
        let response = respond(
            std::slice::from_ref(&CORRUPT),
            CSP,
            &Method::GET,
            "/assets/corrupt-0000.js",
            &HeaderMap::new(),
        );
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn head_reports_the_length_of_what_a_get_would_send() {
        let head = |path: &str, accept: Option<&'static str>| {
            let mut map = HeaderMap::new();
            if let Some(accept) = accept {
                map.insert(header::ACCEPT_ENCODING, HeaderValue::from_static(accept));
            }
            respond(&TEST_ASSETS, CSP, &Method::HEAD, path, &map)
        };

        let response = head("/assets/big-9c1d.js", None);
        assert_eq!(header(&response, "content-length"), Some("65536"));
        assert_eq!(header(&response, "etag"), Some("\"cccc\""));
        assert_eq!(body(response).await, b"");

        let response = head("/assets/big-9c1d.js", Some("br"));
        let stored = BIG_BR.len().to_string();
        assert_eq!(header(&response, "content-length"), Some(stored.as_str()));
        assert_eq!(header(&response, "etag"), Some("\"cccc-br\""));

        let response = head("/", None);
        assert_eq!(header(&response, "content-length"), Some("18"));
        let response = head("/", Some("br"));
        assert_eq!(header(&response, "content-length"), Some("8"));
    }

    #[tokio::test]
    async fn matching_if_none_match_is_not_modified() {
        let response = get(
            "/",
            &[
                ("accept-encoding", "br"),
                ("if-none-match", "\"x\", W/\"aaaa-br\""),
            ],
        );
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(header(&response, "etag"), Some("\"aaaa-br\""));
        assert_eq!(body(response).await, b"");

        // The tag of another encoding is another representation.
        let response = get("/", &[("if-none-match", "\"aaaa-br\"")]);
        assert_eq!(response.status(), StatusCode::OK);

        let response = get("/assets/big-9c1d.js", &[("if-none-match", "\"cccc\"")]);
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(body(response).await, b"");

        let response = get(
            "/assets/big-9c1d.js",
            &[("accept-encoding", "br"), ("if-none-match", "\"cccc\"")],
        );
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn head_has_headers_without_a_body() {
        let response = respond(&TEST_ASSETS, CSP, &Method::HEAD, "/", &HeaderMap::new());
        assert_eq!(header(&response, "content-length"), Some("18"));
        assert_eq!(body(response).await, b"");
    }

    #[tokio::test]
    async fn html_gets_the_policy_it_is_served_with() {
        const OTHER: &str = "default-src 'none'; frame-ancestors 'none'";
        let response = router_for(&TEST_ASSETS, OTHER)
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(header(&response, "content-security-policy"), Some(OTHER));
        assert_eq!(header(&response, "x-frame-options"), Some("DENY"));
        assert_eq!(header(&response, "referrer-policy"), Some("no-referrer"));
        assert_eq!(
            header(&response, "cross-origin-opener-policy"),
            Some("same-origin")
        );

        let response = respond(
            &TEST_ASSETS,
            OTHER,
            &Method::GET,
            "/assets/font-77ab.woff2",
            &HeaderMap::new(),
        );
        assert_eq!(header(&response, "content-security-policy"), None);
        assert_eq!(
            header(&response, "cross-origin-resource-policy"),
            Some("same-origin")
        );
    }

    #[tokio::test]
    async fn only_the_page_with_its_own_policy_may_send_forms_elsewhere() {
        let app = router_with_form_page(
            &TEST_ASSETS,
            "/cluster/github-app/continue",
            Some("https://github.com"),
        );
        let policy = async |path: &str| {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            header(&response, "content-security-policy")
                .unwrap_or_default()
                .to_owned()
        };
        let page = policy("/cluster/github-app/continue?state=s").await;
        assert!(
            page.contains("; form-action 'self' https://github.com;"),
            "{page}"
        );
        assert_eq!(page.replace(" https://github.com;", ";"), CSP);
        assert_eq!(policy("/cluster/github-app").await, CSP);
        assert_eq!(policy("/cluster/github-app/continue/x").await, CSP);
    }

    #[test]
    fn other_methods_are_refused() {
        let response = respond(&TEST_ASSETS, CSP, &Method::POST, "/", &HeaderMap::new());
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(header(&response, "allow"), Some("GET, HEAD"));
    }

    /// CI builds with `ZEABUR_UI_DIST` set: the binary must then carry the built interface, with
    /// its encodings, and not the placeholder.
    #[cfg(feature = "interface")]
    #[test]
    fn a_build_with_a_dist_embeds_it() {
        if option_env!("ZEABUR_UI_DIST").is_some_and(|d| !d.is_empty()) {
            assert_eq!(KIND, EmbeddedKind::Dist);
            assert!(assets().iter().any(|a| a.immutable && a.brotli.is_some()));
            assert!(
                assets()
                    .iter()
                    .all(|a| a.identity.is_some() || a.brotli.is_some())
            );
            assert!(
                assets()
                    .iter()
                    .filter(|a| a.path.starts_with("assets/") && a.brotli.is_some())
                    .all(|a| a.identity.is_none())
            );
        } else {
            assert_eq!(KIND, EmbeddedKind::Placeholder);
        }
    }
}
