//! Zeabur Catalog from its API, kept for every request and cached in the cluster.
//!
//! Zeabur reads `catalog.json` at most every `max-age`, with the last answer's `ETag`, and then
//! only the component and template files whose `sourceDigest` changed (see
//! [`zeabur_catalog::api`]). If a file has another digest, the release changed between two reads:
//! Zeabur reads once more, and otherwise keeps the snapshot it has. With
//! `settings.template_fetch` off, Zeabur reads no template file and offers no template.
//!
//! Zeabur's own service account keeps the snapshot, gzipped, in the ConfigMap `zeabur-catalog`.
//! On a person's computer the snapshot lives in memory only.
//!
//! Manifest files are downloaded when a plan needs them, checked against the catalog's
//! `urlDigests`, and kept in memory by digest.
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /api/v1/cluster/catalog` | the catalog release Zeabur reads, when it was read, and why the last read failed |

mod database;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
pub use database::Patch as DatabasePatch;
use futures_util::future::BoxFuture;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::api::{self, ApiError as CatalogError, MAX_FILE, Snapshot};
use zeabur_catalog::readme::{self, Block, Language};
use zeabur_catalog::{Catalog as Templates, Component};
use zeabur_catalog_engine::steps::{self as engine, Download, Manifests};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::ConfigMap;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::k8s_openapi::{ByteString, Resource as _};
use zeabur_kube::{Cluster, ObjectTarget, ResourceRef, WriteBody, WriteRequest};
use zeabur_modules::databases::Engine;

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};

/// The ConfigMap the snapshot is cached in.
pub const CACHE: &str = "zeabur-catalog";
/// Its key.
const KEY: &str = "snapshot.json.gz";
/// How long an answer stays fresh: the API's `max-age`.
const FRESH: Duration = Duration::from_mins(10);
/// How long to wait after a failed read.
const RETRY: Duration = Duration::from_mins(1);
/// How long a failed first read waits before the next one: short, as there is nothing to serve.
const RETRY_FIRST: Duration = Duration::from_secs(5);
/// The largest manifest file Zeabur downloads; the Gateway API's is over 1 MiB.
const MAX_MANIFEST: usize = 16 << 20;
/// How long downloading one manifest file may take, redirects included.
const DOWNLOAD: Duration = Duration::from_mins(1);

/// One answer of the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// `200`, with the body and its `ETag`.
    Body {
        /// The body.
        bytes: Vec<u8>,
        /// The `ETag`.
        etag: Option<String>,
    },
    /// `304`: the file named by the `ETag` sent is current.
    NotModified,
}

/// Reads a file of the API.
pub trait Fetch: Send + Sync {
    /// `GET url`, with `If-None-Match: etag` when there is one.
    fn get(&self, url: String, etag: Option<String>) -> BoxFuture<'_, Result<Fetched, String>>;

    /// `GET url` of a manifest file: its body.
    fn download(&self, url: String) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        Box::pin(async move {
            match self.get(url.clone(), None).await? {
                Fetched::Body { bytes, .. } => Ok(bytes),
                Fetched::NotModified => Err(format!("{url} answered 304")),
            }
        })
    }
}

/// Zeabur Catalog's API as [`api::fixture`] holds it, for tests and the demo: each file by its
/// path after `/v3/` (`templates/ollama.json`), passed through `.0`.
#[cfg(any(test, feature = "fixture"))]
#[derive(Debug, Clone, Copy)]
pub struct Fixture(pub fn(&str, Vec<u8>) -> Vec<u8>);

#[cfg(any(test, feature = "fixture"))]
impl Default for Fixture {
    fn default() -> Self {
        Self(|_, bytes| bytes)
    }
}

#[cfg(any(test, feature = "fixture"))]
impl Fetch for Fixture {
    fn get(&self, url: String, _etag: Option<String>) -> BoxFuture<'_, Result<Fetched, String>> {
        Box::pin(async move {
            let name = url
                .split_once("/v3/")
                .map_or(url.as_str(), |(_, name)| name);
            let bytes = (self.0)(name, api::fixture_file(name)?);
            Ok(Fetched::Body { bytes, etag: None })
        })
    }
}

/// [`Fetch`] over HTTPS.
#[derive(Debug)]
pub struct Https(pub zeabur_http::Https);

impl Fetch for Https {
    fn get(&self, url: String, etag: Option<String>) -> BoxFuture<'_, Result<Fetched, String>> {
        Box::pin(async move {
            let mut request =
                axum::http::Request::get(&url).header(axum::http::header::USER_AGENT, "zeabur");
            if let Some(etag) = etag {
                request = request.header(axum::http::header::IF_NONE_MATCH, etag);
            }
            let request = request
                .body(http_body_util::Full::default())
                .map_err(|e| e.to_string())?;
            let (status, headers, bytes) = self.0.exchange_with_headers(request, MAX_FILE).await?;
            match status {
                200 => Ok(Fetched::Body {
                    bytes,
                    etag: headers
                        .get(axum::http::header::ETAG)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned),
                }),
                304 => Ok(Fetched::NotModified),
                _ => Err(format!("{url} answered {status}")),
            }
        })
    }

    fn download(&self, url: String) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        Box::pin(async move { self.0.download(&url, MAX_MANIFEST, DOWNLOAD).await })
    }
}

/// The catalog, kept for every request.
pub struct Catalog {
    url: String,
    fetch: Option<Arc<dyn Fetch>>,
    /// Zeabur's own service account and its namespace, which hold the cache.
    cache: Option<(Arc<dyn Cluster>, String)>,
    /// Whether template files are read.
    templates: bool,
    kept: tokio::sync::Mutex<Kept>,
    /// The manifest files downloaded, by their hex SHA-256.
    files: std::sync::Mutex<BTreeMap<String, Arc<str>>>,
    /// The READMEs read, by catalog commit, template and language.
    readmes: std::sync::Mutex<BTreeMap<ReadmeKey, Vec<Block>>>,
}

type ReadmeKey = (String, String, Language);

/// Why a template's README cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadmeError {
    /// The catalog API did not give the file.
    #[error("Zeabur cannot read {path} of Zeabur Catalog: {why}")]
    Fetch {
        /// The file's path after `/v3/`.
        path: String,
        /// Why.
        why: String,
    },
    /// The file is not UTF-8 text.
    #[error("{path} of Zeabur Catalog is not UTF-8 text: {why}")]
    NotText {
        /// The file's path after `/v3/`.
        path: String,
        /// Why.
        why: String,
    },
}

impl From<ReadmeError> for ApiError {
    fn from(error: ReadmeError) -> Self {
        let kind = match error {
            ReadmeError::Fetch { .. } => Kind::Unavailable,
            ReadmeError::NotText { .. } => Kind::Internal,
        };
        Self::from(Problem::new(kind, error.to_string()))
    }
}

impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Catalog")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Kept {
    snapshot: Option<Arc<Snapshot>>,
    components: Arc<Vec<Component>>,
    templates: Arc<Templates>,
    database_patches: Arc<BTreeMap<Engine, DatabasePatch>>,
    store_patch: Option<Arc<DatabasePatch>>,
    etag: Option<String>,
    next: Option<Instant>,
    error: Option<String>,
    cache_error: Option<String>,
    cache_read: bool,
}

/// The catalog as Zeabur has it now.
#[derive(Debug, Clone)]
pub struct Current {
    /// The snapshot, when one was ever read.
    pub snapshot: Option<Arc<Snapshot>>,
    /// Its components that provide a capability; none before a snapshot is read.
    pub components: Arc<Vec<Component>>,
    /// Its templates that Zeabur offers; none before a snapshot is read.
    pub templates: Arc<Templates>,
    /// The pinned database images available for manual patch updates.
    pub database_patches: Arc<BTreeMap<Engine, DatabasePatch>>,
    /// The pinned object storage image available for manual updates.
    pub store_patch: Option<Arc<DatabasePatch>>,
    /// Why the last read failed.
    pub error: Option<String>,
    /// Why the last snapshot read is not kept in the cluster, only in memory.
    pub cache_error: Option<String>,
}

impl Kept {
    /// Keeps `snapshot`, and the components and templates that come from it.
    fn keep(&mut self, snapshot: Snapshot) {
        let (templates, dropped) = Templates::new(&snapshot);
        for dropped in &dropped {
            tracing::warn!(template = %dropped.id, reason = %dropped.reason, "a Zeabur Catalog template is not offered");
        }
        self.components = Arc::new(zeabur_catalog::catalogue(&snapshot));
        self.database_patches = Arc::new(
            [Engine::Mysql, Engine::Mariadb, Engine::Mongodb]
                .into_iter()
                .filter_map(|engine| Some((engine, DatabasePatch::latest(&templates, engine)?)))
                .collect(),
        );
        self.store_patch = DatabasePatch::latest_store(&templates).map(Arc::new);
        self.templates = Arc::new(templates);
        self.snapshot = Some(Arc::new(snapshot));
    }
}

impl Catalog {
    /// A catalog read from `url` with `fetch` (`None`: it cannot be read, for `why`), cached by
    /// `cache`, with its templates when `templates` is set.
    #[must_use]
    pub fn new(
        url: String,
        fetch: Result<Arc<dyn Fetch>, String>,
        cache: Option<(Arc<dyn Cluster>, String)>,
        templates: bool,
    ) -> Self {
        let (fetch, error) = match fetch {
            Ok(fetch) => (Some(fetch), None),
            Err(why) => (None, Some(why)),
        };
        Self {
            url,
            fetch,
            cache,
            templates,
            kept: tokio::sync::Mutex::new(Kept {
                error,
                ..Kept::default()
            }),
            files: std::sync::Mutex::default(),
            readmes: std::sync::Mutex::default(),
        }
    }

    /// The README of the template `id` of `snapshot` in `wanted`, else in English, with the
    /// language it is in; `None` when the release has neither, as releases before v0.6.3.
    /// Each one is read once per catalog release.
    ///
    /// # Errors
    ///
    /// The file cannot be read, or is not UTF-8 text.
    pub async fn readme(
        &self,
        snapshot: &Snapshot,
        id: &str,
        wanted: Language,
    ) -> Result<Option<(Language, Vec<Block>)>, ReadmeError> {
        let Some(language) = snapshot
            .templates
            .get(id)
            .and_then(|file| wanted.pick(&file.readmes))
        else {
            return Ok(None);
        };
        let commit = &snapshot.index.catalog.commit;
        let key = (commit.clone(), id.to_owned(), language);
        let kept = self
            .readmes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .cloned();
        if let Some(blocks) = kept {
            return Ok(Some((language, blocks)));
        }
        let path = language.path(id);
        let fetch = self.fetch.as_ref().ok_or_else(|| ReadmeError::Fetch {
            path: path.clone(),
            why: "it has no HTTPS client".to_owned(),
        })?;
        let bytes = self
            .file(fetch.as_ref(), &path)
            .await
            .map_err(|e| ReadmeError::Fetch {
                path: path.clone(),
                why: e.to_string(),
            })?;
        let text = String::from_utf8(bytes).map_err(|e| ReadmeError::NotText {
            path,
            why: e.to_string(),
        })?;
        let blocks = readme::parse(&text);
        {
            let mut readmes = self
                .readmes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            readmes.retain(|(c, ..), _| c == commit);
            readmes.insert(key, blocks.clone());
        }
        Ok(Some((language, blocks)))
    }

    /// The files of `downloads`, each downloaded once and used only when its SHA-256 is the
    /// catalog's.
    ///
    /// # Errors
    ///
    /// `503` when a file cannot be downloaded; `422` when its digest differs. Both name the URL.
    pub async fn manifests(&self, downloads: Vec<Download>) -> Result<Manifests, ApiError> {
        let mut manifests = Manifests::new();
        for download in downloads {
            let kept = self
                .files
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&download.sha256)
                .cloned();
            let text = if let Some(text) = kept {
                text
            } else {
                let unavailable = |why: String| {
                    Problem::new(
                        Kind::Unavailable,
                        format!("Zeabur cannot download {}: {why}", download.url),
                    )
                };
                let fetch = self
                    .fetch
                    .as_ref()
                    .ok_or_else(|| unavailable("it has no HTTPS client".to_owned()))?;
                let bytes = fetch
                    .download(download.url.clone())
                    .await
                    .map_err(unavailable)?;
                let text: Arc<str> = engine::verify(&download, bytes)
                    .map_err(|why| Problem::new(Kind::Invalid, why))?
                    .into();
                self.files
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(download.sha256.clone(), Arc::clone(&text));
                text
            };
            manifests.insert(download.url, text);
        }
        Ok(manifests)
    }

    /// The API's base URL, ending in `/`.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The snapshot, read again when the last read is older than the API's `max-age`, or a
    /// minute after a failed read (5 seconds while there is no snapshot). One read goes at a
    /// time, and the others wait for it.
    pub async fn current(&self, now: Instant, fetched_at: Timestamp) -> Current {
        let mut kept = self.kept.lock().await;
        if !kept.cache_read {
            kept.cache_read = true;
            if let Some((cluster, namespace)) = &self.cache {
                match read_cache(cluster.as_ref(), namespace).await {
                    Ok(Some(mut snapshot)) => {
                        // Drop the templates of a cache written while templates were offered.
                        if !self.templates {
                            snapshot.index.templates.clear();
                            snapshot.templates.clear();
                            snapshot.template_problems.clear();
                        }
                        kept.keep(snapshot);
                    }
                    Ok(None) => {}
                    Err(e) => tracing::warn!(error = %e, "the cached Zeabur Catalog is not used"),
                }
            }
        }
        if let Some(fetch) = &self.fetch
            && kept.next.is_none_or(|next| now >= next)
        {
            let mut answer = self.refresh(fetch.as_ref(), &kept, fetched_at).await;
            if matches!(answer, Err(Refusal::Catalog(CatalogError::Mismatch(_)))) {
                answer = self.refresh(fetch.as_ref(), &kept, fetched_at).await;
            }
            match answer {
                Ok(None) => {
                    kept.next = Some(now + FRESH);
                    kept.error = None;
                }
                Ok(Some((snapshot, etag))) => {
                    if let Some((cluster, namespace)) = &self.cache {
                        let written = write_cache(cluster.as_ref(), namespace, &snapshot).await;
                        if let Err(e) = &written {
                            tracing::warn!(error = %e, "the Zeabur Catalog was not cached");
                        }
                        kept.cache_error = written.err();
                    }
                    kept.keep(snapshot);
                    kept.etag = etag;
                    kept.next = Some(now + FRESH);
                    kept.error = None;
                }
                Err(e) => {
                    let wait = if kept.snapshot.is_some() {
                        RETRY
                    } else {
                        RETRY_FIRST
                    };
                    kept.next = Some(now + wait);
                    kept.error = Some(e.to_string());
                }
            }
        }
        Current {
            snapshot: kept.snapshot.clone(),
            components: Arc::clone(&kept.components),
            templates: Arc::clone(&kept.templates),
            database_patches: Arc::clone(&kept.database_patches),
            store_patch: kept.store_patch.clone(),
            error: kept.error.clone(),
            cache_error: kept.cache_error.clone(),
        }
    }

    /// A new snapshot and the `ETag` of its `catalog.json`; `None` when the one kept is current.
    async fn refresh(
        &self,
        fetch: &dyn Fetch,
        kept: &Kept,
        fetched_at: Timestamp,
    ) -> Result<Option<(Snapshot, Option<String>)>, Refusal> {
        let etag = kept.snapshot.as_ref().and_then(|_| kept.etag.clone());
        let url = format!("{}catalog.json", self.url);
        let (bytes, etag) = match fetch.get(url, etag).await.map_err(Refusal::Fetch)? {
            Fetched::NotModified => return Ok(None),
            Fetched::Body { bytes, etag } => (bytes, etag),
        };
        let mut index = api::index(&bytes)?;
        if !self.templates {
            index.templates.clear();
        }
        let previous = kept.snapshot.as_deref();
        // A file the snapshot lacks is asked for again: one an older build could not read, or
        // a template file a cache from before templates were cached never held.
        if previous.is_some_and(|p| p.index == index && p.stale(&index) == (Vec::new(), Vec::new()))
        {
            return Ok(None);
        }
        let ids = |listed: &[api::Entry]| listed.iter().map(|c| c.id.clone()).collect();
        let (components, templates) = previous.map_or_else(
            || (ids(&index.components), ids(&index.templates)),
            |p| p.stale(&index),
        );
        let mut fetched = api::Fetched::default();
        for id in components {
            let bytes = self.file(fetch, &format!("components/{id}.json")).await?;
            let file = api::component(&index, &id, &bytes)?;
            fetched.components.insert(id, file);
        }
        for id in templates {
            let bytes = self.file(fetch, &format!("templates/{id}.json")).await?;
            let file = api::template(&index, &id, &bytes)?;
            fetched.templates.insert(id, file);
        }
        let snapshot = Snapshot::assemble(index, fetched, previous, fetched_at)?;
        let problems = snapshot.problems.iter().chain(&snapshot.template_problems);
        for (id, problem) in problems {
            tracing::warn!(file = %id, error = %problem, "a Zeabur Catalog file does not read");
        }
        Ok(Some((snapshot, etag)))
    }

    /// The body of the API's file `name`.
    async fn file(&self, fetch: &dyn Fetch, name: &str) -> Result<Vec<u8>, Refusal> {
        let url = format!("{}{name}", self.url);
        match fetch.get(url, None).await.map_err(Refusal::Fetch)? {
            Fetched::Body { bytes, .. } => Ok(bytes),
            Fetched::NotModified => Err(Refusal::Fetch(format!("{name} answered 304"))),
        }
    }
}

/// Why a read failed.
#[derive(Debug, thiserror::Error)]
enum Refusal {
    #[error("{0}")]
    Fetch(String),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
}

async fn read_cache(cluster: &dyn Cluster, namespace: &str) -> Result<Option<Snapshot>, String> {
    let resource = ResourceRef::of::<ConfigMap>();
    let Some(object) =
        zeabur_kube::ClusterExt::find_object(cluster, &resource, Some(namespace), CACHE)
            .await
            .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let map: ConfigMap = object.try_parse().map_err(|e| e.to_string())?;
    let Some(bytes) = map.binary_data.and_then(|mut d| d.remove(KEY)) else {
        return Ok(None);
    };
    api::decode(&bytes.0).map(Some).map_err(|e| e.to_string())
}

async fn write_cache(
    cluster: &dyn Cluster,
    namespace: &str,
    snapshot: &Snapshot,
) -> Result<(), String> {
    let bytes = api::encode(snapshot).map_err(|e| e.to_string())?;
    let map = ConfigMap {
        metadata: ObjectMeta {
            name: Some(CACHE.to_owned()),
            namespace: Some(namespace.to_owned()),
            ..ObjectMeta::default()
        },
        binary_data: Some(BTreeMap::from([(KEY.to_owned(), ByteString(bytes))])),
        ..ConfigMap::default()
    };
    let body = serde_json::to_value(&map).map_err(|e| e.to_string())?;
    let request = WriteRequest {
        target: ObjectTarget {
            api_version: ConfigMap::API_VERSION.to_owned(),
            kind: ConfigMap::KIND.to_owned(),
            plural: ConfigMap::URL_PATH_SEGMENT.to_owned(),
            namespace: namespace.to_owned(),
            name: CACHE.to_owned(),
        },
        body: WriteBody::Apply(body),
        dry_run: false,
    };
    cluster
        .write(&request)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The catalog release Zeabur reads.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    /// Where Zeabur reads it.
    pub url: String,
    /// The release, `0.7.0`; absent when Zeabur has never read one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The release's commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// When it was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<Timestamp>,
    /// Why the last read failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why the release read is kept in memory only, not in the ConfigMap `zeabur-catalog`, so
    /// a restart reads the catalog again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_error: Option<String>,
}

/// The catalog release Zeabur reads, when it was read, and why the last read failed.
#[utoipa::path(get, path = "/api/v1/cluster/catalog", tag = "cluster", operation_id = "getCatalog",
    responses((status = 200, body = CatalogView),
              Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(_): Person,
) -> Result<Json<CatalogView>, ApiError> {
    let current = current(&state).await;
    let release = current.snapshot.as_ref().map(|s| &s.index.catalog);
    Ok(Json(CatalogView {
        url: state.catalog.url().to_owned(),
        version: release.map(|r| r.version.clone()),
        commit: release.map(|r| r.commit.clone()),
        fetched_at: current.snapshot.as_ref().map(|s| s.fetched_at),
        error: current.error,
        cache_error: current.cache_error,
    }))
}

/// The catalog now, read again when it is stale.
pub(crate) async fn current(state: &AppState) -> Current {
    let now = (state.clock)();
    let fetched_at = Timestamp::from_second(now.as_second()).unwrap_or(now);
    state.catalog.current(Instant::now(), fetched_at).await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn second(n: i64) -> Timestamp {
        Timestamp::from_second(n).unwrap()
    }

    fn index_file() -> Vec<u8> {
        api::fixture_file("catalog.json").unwrap()
    }

    fn cert_manager() -> Vec<u8> {
        api::fixture_file("components/cert-manager.json").unwrap()
    }

    /// The API with cert-manager only; counts the reads.
    struct Fake {
        index: Mutex<Vec<u8>>,
        reads: Mutex<Vec<String>>,
        down: Mutex<bool>,
    }

    impl Fake {
        fn new() -> Arc<Self> {
            let mut index: serde_json::Value = serde_json::from_slice(&index_file()).unwrap();
            index["components"]
                .as_array_mut()
                .unwrap()
                .retain(|c| c["id"] == "cert-manager");
            Arc::new(Self {
                index: Mutex::new(serde_json::to_vec(&index).unwrap()),
                reads: Mutex::new(Vec::new()),
                down: Mutex::new(false),
            })
        }
    }

    impl Fetch for Fake {
        fn get(&self, url: String, etag: Option<String>) -> BoxFuture<'_, Result<Fetched, String>> {
            Box::pin(async move {
                self.reads.lock().unwrap().push(url.clone());
                if *self.down.lock().unwrap() {
                    return Err("connection refused".to_owned());
                }
                if url.ends_with("catalog.json") {
                    if etag.as_deref() == Some("\"a\"") {
                        return Ok(Fetched::NotModified);
                    }
                    return Ok(Fetched::Body {
                        bytes: self.index.lock().unwrap().clone(),
                        etag: Some("\"a\"".to_owned()),
                    });
                }
                Ok(Fetched::Body {
                    bytes: cert_manager(),
                    etag: None,
                })
            })
        }
    }

    fn catalog(fake: &Arc<Fake>, cache: Option<Arc<dyn Cluster>>) -> Catalog {
        let fetch: Arc<dyn Fetch> = Arc::<Fake>::clone(fake);
        Catalog::new(
            "https://catalog.test/v3/".to_owned(),
            Ok(fetch),
            cache.map(|c| (c, "zeabur".to_owned())),
            false,
        )
    }

    fn fixture(templates: bool) -> Catalog {
        Catalog::new(
            "https://catalog.test/v3/".to_owned(),
            Ok(Arc::new(Fixture::default())),
            None,
            templates,
        )
    }

    #[tokio::test]
    async fn the_snapshot_gives_the_components_and_the_templates_with_their_measurements() {
        let now = fixture(true).current(Instant::now(), second(0)).await;
        assert_eq!(now.error, None);
        assert!(now.components.iter().any(|c| c.id == "traefik"));
        assert!(now.templates.template("ghost").is_ok());
        assert!(now.templates.idle("ghost").is_some());

        let without = fixture(false).current(Instant::now(), second(0)).await;
        assert!(without.components.iter().any(|c| c.id == "traefik"));
        assert!(without.templates.template("ghost").is_err());
        assert!(!without.snapshot.unwrap().templates.contains_key("ghost"));
    }

    #[tokio::test]
    async fn a_fresh_snapshot_is_not_read_again_and_a_stale_one_asks_with_its_etag() {
        let fake = Fake::new();
        let catalog = catalog(&fake, None);
        let start = Instant::now();
        let first = catalog.current(start, second(0)).await;
        let version = api::index(&index_file()).unwrap().catalog.version;
        assert_eq!(first.snapshot.unwrap().index.catalog.version, version);
        assert_eq!(fake.reads.lock().unwrap().len(), 2);

        catalog
            .current(start + Duration::from_secs(5), second(1))
            .await;
        assert_eq!(fake.reads.lock().unwrap().len(), 2);

        let later = catalog.current(start + FRESH, second(2)).await;
        assert_eq!(later.snapshot.unwrap().fetched_at, second(0));
        assert_eq!(fake.reads.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn without_network_the_snapshot_kept_is_used_and_the_error_named() {
        let fake = Fake::new();
        let kept = catalog(&fake, None);
        let start = Instant::now();
        kept.current(start, second(0)).await;
        *fake.down.lock().unwrap() = true;
        let now = kept.current(start + FRESH, second(1)).await;
        assert!(now.snapshot.is_some());
        assert_eq!(now.error.as_deref(), Some("connection refused"));

        let fresh = Fake::new();
        *fresh.down.lock().unwrap() = true;
        let never = catalog(&fresh, None).current(start, second(0)).await;
        assert!(never.snapshot.is_none());
        assert!(never.error.is_some());
    }

    #[tokio::test]
    async fn a_failed_first_read_is_tried_again_after_a_few_seconds() {
        let fake = Fake::new();
        *fake.down.lock().unwrap() = true;
        let catalog = catalog(&fake, None);
        let start = Instant::now();
        catalog.current(start, second(0)).await;
        catalog
            .current(start + Duration::from_secs(1), second(1))
            .await;
        assert_eq!(fake.reads.lock().unwrap().len(), 1);

        *fake.down.lock().unwrap() = false;
        let now = catalog.current(start + RETRY_FIRST, second(2)).await;
        assert!(now.snapshot.is_some());
        assert!(now.error.is_none());
    }

    #[tokio::test]
    async fn a_newer_release_with_fields_it_does_not_know_is_used() {
        let fake = Fake::new();
        let mut index: serde_json::Value =
            serde_json::from_slice(&fake.index.lock().unwrap()).unwrap();
        index["catalog"]["version"] = "0.6.0".into();
        index["catalog"]["added"] = true.into();
        index["added"] = serde_json::json!({"a": 1});
        *fake.index.lock().unwrap() = serde_json::to_vec(&index).unwrap();
        let now = catalog(&fake, None)
            .current(Instant::now(), second(0))
            .await;
        assert!(now.error.is_none());
        assert_eq!(now.snapshot.unwrap().index.catalog.version, "0.6.0");
    }

    #[tokio::test]
    async fn the_cluster_cache_outlives_a_restart() {
        let cluster: Arc<dyn Cluster> = Arc::new(zeabur_kube::memory::MemoryCluster::new(
            zeabur_kube::memory::State::default(),
        ));
        let fake = Fake::new();
        catalog(&fake, Some(Arc::clone(&cluster)))
            .current(Instant::now(), second(0))
            .await;

        let offline = Fake::new();
        *offline.down.lock().unwrap() = true;
        let now = catalog(&offline, Some(cluster))
            .current(Instant::now(), second(1))
            .await;
        assert_eq!(now.snapshot.unwrap().fetched_at, second(0));
        assert!(now.error.is_some());
    }

    #[tokio::test]
    async fn a_cache_with_templates_offers_none_after_a_restart_with_templates_off() {
        let cluster: Arc<dyn Cluster> = Arc::new(zeabur_kube::memory::MemoryCluster::new(
            zeabur_kube::memory::State::default(),
        ));
        let cached = |fetch: Result<Arc<dyn Fetch>, String>, templates| {
            Catalog::new(
                "https://catalog.test/v3/".to_owned(),
                fetch,
                Some((Arc::clone(&cluster), "zeabur".to_owned())),
                templates,
            )
        };
        let before = cached(Ok(Arc::new(Fixture::default())), true)
            .current(Instant::now(), second(0))
            .await;
        assert!(before.templates.template("ghost").is_ok());

        let now = cached(Err("offline".to_owned()), false)
            .current(Instant::now(), second(1))
            .await;
        assert!(now.components.iter().any(|c| c.id == "traefik"));
        assert!(now.templates.template("ghost").is_err());
        assert!(!now.snapshot.unwrap().templates.contains_key("ghost"));
    }

    #[tokio::test]
    async fn a_cache_that_lists_templates_without_their_files_reads_them() {
        let cluster: Arc<dyn Cluster> = Arc::new(zeabur_kube::memory::MemoryCluster::new(
            zeabur_kube::memory::State::default(),
        ));
        let mut old = api::fixture().unwrap();
        old.templates.clear();
        write_cache(cluster.as_ref(), "zeabur", &old).await.unwrap();

        let now = Catalog::new(
            "https://catalog.test/v3/".to_owned(),
            Ok(Arc::new(Fixture::default())),
            Some((cluster, "zeabur".to_owned())),
            true,
        )
        .current(Instant::now(), second(1))
        .await;
        assert_eq!(now.error, None);
        assert!(now.templates.template("ghost").is_ok());
    }

    #[tokio::test]
    async fn a_cached_file_that_did_not_read_is_read_again_after_a_restart() {
        let cluster: Arc<dyn Cluster> = Arc::new(zeabur_kube::memory::MemoryCluster::new(
            zeabur_kube::memory::State::default(),
        ));
        let fake = Fake::new();
        let mut listed = api::index(&fake.index.lock().unwrap()).unwrap();
        listed.templates.clear();
        let unread = api::Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), Err("too new".to_owned()))]),
            ..api::Fetched::default()
        };
        let old = Snapshot::assemble(listed, unread, None, second(0)).unwrap();
        write_cache(cluster.as_ref(), "zeabur", &old).await.unwrap();

        let now = catalog(&fake, Some(cluster))
            .current(Instant::now(), second(1))
            .await;
        let snapshot = now.snapshot.unwrap();
        assert!(snapshot.problems.is_empty());
        assert!(snapshot.components.contains_key("cert-manager"));
    }

    #[tokio::test]
    async fn a_cache_that_cannot_be_written_is_named() {
        let mut state = zeabur_kube::memory::State::default();
        state.forbidden_writes.insert(format!("ConfigMap/{CACHE}"));
        let cluster: Arc<dyn Cluster> = Arc::new(zeabur_kube::memory::MemoryCluster::new(state));
        let now = catalog(&Fake::new(), Some(cluster))
            .current(Instant::now(), second(0))
            .await;
        assert!(now.snapshot.is_some());
        assert!(now.cache_error.unwrap().contains(CACHE));
    }
}
