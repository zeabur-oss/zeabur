//! A client of GitHub's REST API for the cluster's GitHub App (see
//! [`crate::cluster::github_app`]): the manifest conversion, the App's installations, and the
//! repositories an installation can read. The form of a new service also reads the `Dockerfile` of
//! a public repository with it, without credentials (see [`crate::git`]).
//!
//! The App signs in with a JWT that its private key signs with RS256 [gh-jwt]; an installation
//! with an installation access token that the JWT gets [gh-token]. Zeabur keeps neither: each
//! request reads the key from the App's Secret as the person, and asks again.
//!
//! [gh-jwt]: https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-json-web-token-jwt-for-a-github-app
//! [gh-token]: https://docs.github.com/en/rest/apps/apps#create-an-installation-access-token-for-an-app

use axum::http::{self, Request};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use bytes::Bytes;
use http_body_util::Full;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "the raw GitHub API answer before it reads as its type"
)]
use serde_json::Value;
use zeabur_http::Https;

/// The most a GitHub answer may be.
const LIMIT: usize = 4 * 1024 * 1024;
/// The most pages of 100 installations or repositories per request.
const PAGES: u32 = 10;
/// The REST API version these requests follow [gh-versions].
///
/// [gh-versions]: https://docs.github.com/en/rest/about-the-rest-api/api-versions
const VERSION: &str = "2022-11-28";

/// The App's credentials, as GitHub's manifest conversion gives them [gh-manifest].
///
/// [gh-manifest]: https://docs.github.com/en/rest/apps/apps#create-a-github-app-from-a-manifest
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Conversion {
    pub id: u64,
    pub slug: String,
    pub client_id: String,
    pub pem: String,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub owner: Option<Account>,
}

/// A user or organization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Account {
    pub login: String,
    #[serde(rename = "type", default)]
    pub kind: String,
}

/// One installation of the App [gh-installations].
///
/// [gh-installations]: https://docs.github.com/en/rest/apps/apps#list-installations-for-the-authenticated-app
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Installation {
    pub id: i64,
    pub account: Account,
    #[serde(default)]
    pub repository_selection: String,
    #[serde(default)]
    pub html_url: String,
}

/// A repository an installation can read [gh-repositories].
///
/// [gh-repositories]: https://docs.github.com/en/rest/apps/installations#list-repositories-accessible-to-the-app-installation
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Repository {
    pub full_name: String,
    #[serde(default)]
    pub default_branch: String,
    #[serde(default)]
    pub private: bool,
}

/// An entry of a folder in a repository [gh-contents].
///
/// [gh-contents]: https://docs.github.com/en/rest/repos/contents#get-repository-content
#[derive(Debug, Deserialize)]
struct Entry {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

/// A file of a repository, its text in Base64 with line breaks [gh-contents].
///
/// [gh-contents]: https://docs.github.com/en/rest/repos/contents#get-repository-content
#[derive(Debug, Deserialize)]
struct File {
    content: String,
}

/// GitHub's REST API at `api`.
pub(crate) struct GitHub<'a> {
    pub http: &'a Https,
    pub api: &'a str,
}

/// The JWT of the App `issuer` (its client ID, or its ID), valid from a minute before `now` for
/// nine minutes, as GitHub allows at most ten.
pub(crate) fn jwt(issuer: &str, pem: &str, now: i64) -> Result<String, String> {
    #[derive(Serialize)]
    struct Claims<'a> {
        iat: i64,
        exp: i64,
        iss: &'a str,
    }
    // The signed header, byte for byte.
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = serde_json::to_string(&Claims {
        iat: now - 60,
        exp: now + 9 * 60,
        iss: issuer,
    })
    .map_err(|e| e.to_string())?;
    let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims));
    let signature = zeabur_core::crypto::sign_rs256(pem, input.as_bytes())
        .map_err(|e| format!("the App's private key: {e}"))?;
    Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

impl GitHub<'_> {
    #[expect(
        clippy::disallowed_types,
        reason = "the raw GitHub API answer before it reads as its type"
    )]
    async fn call(
        &self,
        method: http::Method,
        path: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        let url = format!("{}{path}", self.api.trim_end_matches('/'));
        let mut request = Request::builder()
            .method(method)
            .uri(&url)
            .header(http::header::USER_AGENT, "zeabur")
            .header(http::header::ACCEPT, "application/vnd.github+json")
            .header("x-github-api-version", VERSION);
        if let Some(bearer) = bearer {
            let mut value = http::HeaderValue::from_str(&format!("Bearer {bearer}"))
                .map_err(|e| e.to_string())?;
            value.set_sensitive(true);
            request = request.header(http::header::AUTHORIZATION, value);
        }
        if body.is_some() {
            request = request.header(http::header::CONTENT_TYPE, "application/json");
        }
        let body = body.map_or_else(Full::default, |b| Full::new(Bytes::from(b.to_string())));
        let request = request.body(body).map_err(|e| e.to_string())?;
        let (status, body) = self.http.exchange(request, LIMIT).await?;
        let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        Ok((status, value))
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "the raw GitHub API answer before it reads as its type"
    )]
    async fn expect<T: serde::de::DeserializeOwned>(
        &self,
        method: http::Method,
        path: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
        want: u16,
    ) -> Result<T, String> {
        let (status, value) = self.call(method, path, bearer, body).await?;
        if status != want {
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("no message");
            return Err(format!("GitHub answered {status}: {message}"));
        }
        serde_json::from_value(value).map_err(|e| format!("GitHub's answer is not expected: {e}"))
    }

    /// The App made from a manifest, by the `code` GitHub sent back; a code works once, for an
    /// hour.
    pub(crate) async fn convert(&self, code: &str) -> Result<Conversion, String> {
        if code.is_empty()
            || !code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("the code GitHub sent back is not valid".to_owned());
        }
        self.expect(
            http::Method::POST,
            &format!("/app-manifests/{code}/conversions"),
            None,
            None,
            201,
        )
        .await
    }

    /// The App's installations, by its `jwt`.
    pub(crate) async fn installations(&self, jwt: &str) -> Result<Vec<Installation>, String> {
        // Only a complete list can tell us which grants have lost their installation.
        let mut found = Vec::new();
        for page in 1..=PAGES {
            let batch: Vec<Installation> = self
                .expect(
                    http::Method::GET,
                    &format!("/app/installations?per_page=100&page={page}"),
                    Some(jwt),
                    None,
                    200,
                )
                .await?;
            let last = batch.len() < 100;
            found.extend(batch);
            if last {
                return Ok(found);
            }
        }
        Err("GitHub returned too many installations to verify the grants.".to_owned())
    }

    /// One installation of the App, by its `jwt`.
    pub(crate) async fn installation(&self, jwt: &str, id: i64) -> Result<Installation, String> {
        self.expect(
            http::Method::GET,
            &format!("/app/installations/{id}"),
            Some(jwt),
            None,
            200,
        )
        .await
    }

    /// The repositories installation `id` can read, with a token that may read their metadata
    /// only; at most [`PAGES`] pages of 100.
    pub(crate) async fn repositories(&self, jwt: &str, id: i64) -> Result<Vec<Repository>, String> {
        #[derive(Deserialize)]
        struct Token {
            token: String,
        }
        #[derive(Deserialize)]
        struct Page {
            total_count: usize,
            repositories: Vec<Repository>,
        }
        #[derive(Serialize)]
        struct TokenRequest {
            permissions: Permissions,
        }
        #[derive(Serialize)]
        struct Permissions {
            metadata: &'static str,
        }
        let body = serde_json::to_value(TokenRequest {
            permissions: Permissions { metadata: "read" },
        })
        .map_err(|e| e.to_string())?;
        let Token { token } = self
            .expect(
                http::Method::POST,
                &format!("/app/installations/{id}/access_tokens"),
                Some(jwt),
                Some(&body),
                201,
            )
            .await?;
        let mut out = Vec::new();
        for page in 1..=PAGES {
            let Page {
                total_count,
                repositories,
            } = self
                .expect(
                    http::Method::GET,
                    &format!("/installation/repositories?per_page=100&page={page}"),
                    Some(&token),
                    None,
                    200,
                )
                .await?;
            let short = repositories.len() < 100;
            out.extend(repositories);
            if out.len() == total_count {
                out.sort_by(|a, b| a.full_name.cmp(&b.full_name));
                return Ok(out);
            }
            if short || out.len() > total_count {
                break;
            }
        }
        Err("GitHub did not return the full repository list. Select fewer repositories for the installation and try again.".to_owned())
    }

    /// The `Dockerfile` in `folder` of a public repository on `branch` (empty: the default one),
    /// read without credentials in at most two requests; `None` when the folder has none. The
    /// caller checks that each is a plain path.
    pub(crate) async fn dockerfile(
        &self,
        repository: &str,
        branch: &str,
        folder: &str,
    ) -> Result<Option<String>, String> {
        let reference = if branch.is_empty() {
            String::new()
        } else {
            format!("?ref={branch}")
        };
        let contents = format!("/repos/{repository}/contents");
        let folder = if folder.is_empty() {
            contents
        } else {
            format!("{contents}/{folder}")
        };
        let entries: Vec<Entry> = self
            .expect(
                http::Method::GET,
                &format!("{folder}{reference}"),
                None,
                None,
                200,
            )
            .await?;
        if !entries
            .iter()
            .any(|e| e.name == "Dockerfile" && e.kind != "dir")
        {
            return Ok(None);
        }
        let File { mut content } = self
            .expect(
                http::Method::GET,
                &format!("{folder}/Dockerfile{reference}"),
                None,
                None,
                200,
            )
            .await?;
        content.retain(|c| !c.is_ascii_whitespace());
        let text = STANDARD.decode(content).map_err(|e| e.to_string())?;
        Ok(Some(String::from_utf8_lossy(&text).into_owned()))
    }
}
