//! Zeabur Catalog from its API, kept for every request and cached in the cluster.
//!
//! Zeabur reads `catalog.json` at most every `max-age`, with the last answer's `ETag`, and then
//! only the component and template files whose `sourceDigest` changed (see
//! [`zeabur_catalog::api`]). If a file has another digest, the release changed between two reads:
//! Zeabur reads once more, and otherwise keeps the snapshot it has. With
//! `settings.template_fetch` off, Zeabur reads no template file and offers no template.
//!
//! A request gets the snapshot kept at once, and a task beside it reads the newer one. Only while
//! there is no snapshot does a request wait for the read.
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
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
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
/// How many component and template files Zeabur reads at a time.
const AT_ONCE: usize = 8;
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
/// path after `/v4/` (`templates/ollama.json`), passed through `.0`.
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
                .split_once("/v4/")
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
    cache: Option<(Arc<crate::access::OwnAccess>, String)>,
    /// Whether template files are read.
    templates: bool,
    kept: std::sync::Mutex<Kept>,
    /// Held while the catalog is read, so one read goes at a time.
    reading: Arc<tokio::sync::Mutex<()>>,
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
        /// The file's path after `/v4/`.
        path: String,
        /// Why.
        why: String,
    },
    /// The file is not UTF-8 text.
    #[error("{path} of Zeabur Catalog is not UTF-8 text: {why}")]
    NotText {
        /// The file's path after `/v4/`.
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
    current: Current,
    etag: Option<String>,
    /// When to read again; at once while there is none.
    next: Option<Instant>,
    /// Whether the cluster still lacks this snapshot.
    unsaved: bool,
}

impl Kept {
    fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }
}

/// The catalog as Zeabur has it now.
#[derive(Debug, Clone, Default)]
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

impl Current {
    /// `snapshot`, and the components and templates that come from it.
    fn of(snapshot: Snapshot) -> Self {
        let (templates, dropped) = Templates::new(&snapshot);
        for dropped in &dropped {
            tracing::warn!(template = %dropped.id, reason = %dropped.reason, "a Zeabur Catalog template is not offered");
        }
        Self {
            components: Arc::new(zeabur_catalog::catalogue(&snapshot)),
            database_patches: Arc::new(
                [Engine::Mysql, Engine::Mariadb, Engine::Mongodb]
                    .into_iter()
                    .filter_map(|engine| Some((engine, DatabasePatch::latest(&templates, engine)?)))
                    .collect(),
            ),
            store_patch: DatabasePatch::latest_store(&templates).map(Arc::new),
            templates: Arc::new(templates),
            snapshot: Some(Arc::new(snapshot)),
            error: None,
            cache_error: None,
        }
    }
}

impl Catalog {
    /// A catalog read from `url` with `fetch` (`None`: it cannot be read, for `why`), cached by
    /// `cache`, with its templates when `templates` is set.
    #[must_use]
    pub fn new(
        url: String,
        fetch: Result<Arc<dyn Fetch>, String>,
        cache: Option<(Arc<crate::access::OwnAccess>, String)>,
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
            kept: std::sync::Mutex::new(Kept {
                current: Current {
                    error,
                    ..Current::default()
                },
                ..Kept::default()
            }),
            reading: Arc::default(),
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

    fn with<T>(&self, use_it: impl FnOnce(&mut Kept) -> T) -> T {
        use_it(
            &mut self
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// The snapshot kept. When the last read is older than the API's `max-age`, or a minute after
    /// a failed one, a task beside the caller reads it again. While there is no snapshot, the
    /// caller waits for the copy in the cluster, or else for the API, which is asked again 5
    /// seconds after a failed read.
    pub async fn current(self: &Arc<Self>, now: Instant, fetched_at: Timestamp) -> Current {
        if self.with(|kept| kept.current.snapshot.is_none()) {
            let _turn = self.reading.lock().await;
            self.first(now, fetched_at).await;
        }
        let (current, due) = self.with(|kept| (kept.current.clone(), kept.due(now)));
        if due
            && current.snapshot.is_some()
            && let Ok(turn) = Arc::clone(&self.reading).try_lock_owned()
        {
            let catalog = Arc::clone(self);
            tokio::spawn(async move {
                catalog.read(now, fetched_at).await;
                drop(turn);
            });
        }
        current
    }

    async fn copy(&self) -> Result<Option<(&dyn Cluster, &str)>, crate::access::OwnAccessError> {
        let Some((own, namespace)) = &self.cache else {
            return Ok(None);
        };
        for verb in ["get", "patch"] {
            own.check(zeabur_core::problem::Denied::new(
                verb,
                "",
                "configmaps",
                Some(namespace),
                Some(CACHE),
            ))
            .await?;
        }
        Ok(own
            .client
            .as_deref()
            .map(|client| (client, namespace.as_str())))
    }

    /// The first snapshot: the copy in the cluster, or else the API's.
    async fn first(&self, now: Instant, fetched_at: Timestamp) {
        if !self.with(|kept| kept.current.snapshot.is_none() && kept.due(now)) {
            return;
        }
        if let Ok(Some((cluster, namespace))) = self.copy().await {
            match read_cache(cluster, namespace).await {
                Ok(Some(mut snapshot)) => {
                    // Drop the templates of a cache written while templates were offered.
                    if !self.templates {
                        snapshot.index.templates.clear();
                        snapshot.templates.clear();
                        snapshot.template_problems.clear();
                    }
                    let current = Current::of(snapshot);
                    self.with(|kept| {
                        let error = kept.current.error.take();
                        kept.current = Current { error, ..current };
                    });
                    return;
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e, "the cached Zeabur Catalog is not used"),
            }
        }
        self.read(now, fetched_at).await;
    }

    /// Reads the API, unless a read since `now` did, and keeps what it answers.
    async fn read(&self, now: Instant, fetched_at: Timestamp) {
        let Some((previous, etag, unsaved)) = self.with(|kept| {
            kept.due(now).then(|| {
                (
                    kept.current.snapshot.clone(),
                    kept.etag.clone(),
                    kept.unsaved,
                )
            })
        }) else {
            return;
        };
        let failed = now
            + if previous.is_some() {
                RETRY
            } else {
                RETRY_FIRST
            };
        let Some(fetch) = &self.fetch else {
            self.with(|kept| kept.next = Some(failed));
            return;
        };
        let (fetch, previous) = (fetch.as_ref(), previous.as_deref());
        let mut answer = self.newer(fetch, previous, etag.clone(), fetched_at).await;
        if matches!(answer, Err(Refusal::Catalog(CatalogError::Mismatch(_)))) {
            answer = self.newer(fetch, previous, etag, fetched_at).await;
        }
        match answer {
            Ok(None) => {
                let saved = match previous {
                    Some(snapshot) if unsaved => self.write(snapshot).await,
                    _ => Ok(()),
                };
                self.with(|kept| {
                    kept.next = Some(now + FRESH);
                    kept.unsaved = saved.is_err();
                    kept.current.error = None;
                    kept.current.cache_error = saved.err().flatten();
                });
            }
            Ok(Some((snapshot, etag))) => {
                let saved = self.write(&snapshot).await;
                let unsaved = saved.is_err();
                let current = Current {
                    cache_error: saved.err().flatten(),
                    ..Current::of(snapshot)
                };
                self.with(|kept| {
                    *kept = Kept {
                        current,
                        etag,
                        next: Some(now + FRESH),
                        unsaved,
                    };
                });
            }
            Err(e) => self.with(|kept| {
                kept.next = Some(failed);
                kept.current.error = Some(e.to_string());
            }),
        }
    }

    /// Keeps `snapshot` in the cluster. The error is why it could not, or none when an
    /// administrator turned the copy off.
    async fn write(&self, snapshot: &Snapshot) -> Result<(), Option<String>> {
        use crate::access::OwnAccessError;
        let (cluster, namespace) = match self.copy().await {
            Ok(Some(copy)) => copy,
            Ok(None) => return Ok(()),
            Err(OwnAccessError::DisabledByAdmin) => return Err(None),
            Err(OwnAccessError::Unavailable) => {
                return Err(Some(
                    "Zeabur could not check its own permission.".to_owned(),
                ));
            }
        };
        write_cache(cluster, namespace, snapshot)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "the Zeabur Catalog was not cached");
                Some(error)
            })
    }

    /// A new snapshot and the `ETag` of its `catalog.json`; `None` when `previous` is
    /// current, whose `ETag` is `etag`.
    async fn newer(
        &self,
        fetch: &dyn Fetch,
        previous: Option<&Snapshot>,
        etag: Option<String>,
        fetched_at: Timestamp,
    ) -> Result<Option<(Snapshot, Option<String>)>, Refusal> {
        let url = format!("{}catalog.json", self.url);
        let (bytes, etag) = match fetch.get(url, etag).await.map_err(Refusal::Fetch)? {
            Fetched::NotModified => return Ok(None),
            Fetched::Body { bytes, etag } => (bytes, etag),
        };
        let mut index = api::index(&bytes)?;
        if !self.templates {
            index.templates.clear();
        }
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
        let component = async |id: String| {
            let bytes = self.file(fetch, &format!("components/{id}.json")).await?;
            let file = api::component(&index, &id, &bytes)?;
            Ok::<_, Refusal>((id, file))
        };
        let template = async |id: String| {
            let bytes = self.file(fetch, &format!("templates/{id}.json")).await?;
            let file = api::template(&index, &id, &bytes)?;
            Ok::<_, Refusal>((id, file))
        };
        let fetched = api::Fetched {
            components: stream::iter(components)
                .map(component)
                .buffer_unordered(AT_ONCE)
                .try_collect()
                .await?,
            templates: stream::iter(templates)
                .map(template)
                .buffer_unordered(AT_ONCE)
                .try_collect()
                .await?,
        };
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

/// The snapshot kept, and what comes from it; `503` when Zeabur never read one.
pub(crate) async fn read(state: &AppState) -> Result<(Arc<Snapshot>, Current), ApiError> {
    let current = current(state).await;
    let snapshot = current.snapshot.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Unavailable,
            format!(
                "Zeabur cannot reach Zeabur Catalog at {}: {}",
                state.catalog.url(),
                current.error.as_deref().unwrap_or_default()
            ),
        ))
    })?;
    Ok((snapshot, current))
}

/// The catalog now; a stale one is read again beside the request.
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

    fn catalog_of(
        fetch: Result<Arc<dyn Fetch>, String>,
        cache: Option<Arc<dyn Cluster>>,
        templates: bool,
    ) -> Arc<Catalog> {
        Arc::new(Catalog::new(
            "https://catalog.test/v4/".to_owned(),
            fetch,
            cache.map(|c| (crate::access::OwnAccess::new(Some(c)), "zeabur".to_owned())),
            templates,
        ))
    }

    fn catalog(fake: &Arc<Fake>, cache: Option<Arc<dyn Cluster>>) -> Arc<Catalog> {
        let fetch: Arc<dyn Fetch> = Arc::<Fake>::clone(fake);
        catalog_of(Ok(fetch), cache, false)
    }

    fn fixture(templates: bool) -> Arc<Catalog> {
        catalog_of(Ok(Arc::new(Fixture::default())), None, templates)
    }

    fn memory() -> Arc<dyn Cluster> {
        Arc::new(zeabur_kube::memory::MemoryCluster::new(
            zeabur_kube::memory::State::default(),
        ))
    }

    /// The catalog at `now`, after the read that the first request starts beside itself.
    async fn after_the_read(
        catalog: &Arc<Catalog>,
        now: Instant,
        fetched_at: Timestamp,
    ) -> Current {
        catalog.current(now, fetched_at).await;
        drop(catalog.reading.lock().await);
        catalog.current(now, fetched_at).await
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

        let later = after_the_read(&catalog, start + FRESH, second(2)).await;
        assert_eq!(later.snapshot.unwrap().fetched_at, second(0));
        assert_eq!(fake.reads.lock().unwrap().len(), 3);
    }

    /// Given a snapshot kept and an API that does not answer, when the snapshot is stale or a
    /// restarted Zeabur finds it in the cluster, then a request gets it at once.
    #[tokio::test]
    async fn a_request_does_not_wait_for_the_read_of_a_newer_release() {
        /// Never answers.
        struct Silent;
        impl Fetch for Silent {
            fn get(&self, _: String, _: Option<String>) -> BoxFuture<'_, Result<Fetched, String>> {
                Box::pin(std::future::pending())
            }
        }
        let cluster = memory();
        catalog(&Fake::new(), Some(Arc::clone(&cluster)))
            .current(Instant::now(), second(0))
            .await;

        let restarted = catalog_of(Ok(Arc::new(Silent)), Some(cluster), false);
        for _ in 0..2 {
            let current = restarted.current(Instant::now(), second(1));
            let now = tokio::time::timeout(Duration::from_secs(5), current)
                .await
                .unwrap();
            assert!(now.snapshot.is_some());
        }
    }

    /// Given a cluster without internet whose first read of the stored snapshot fails, when the
    /// catalog is asked again, then the stored snapshot is read.
    #[tokio::test]
    async fn a_stored_snapshot_that_could_not_be_read_is_asked_for_again() {
        let cluster =
            zeabur_kube::memory::MemoryCluster::new(zeabur_kube::memory::State::default());
        let stored: Arc<dyn Cluster> = Arc::new(cluster.clone());
        catalog(&Fake::new(), Some(Arc::clone(&stored)))
            .current(Instant::now(), second(0))
            .await;

        let offline = Fake::new();
        *offline.down.lock().unwrap() = true;
        let restarted = catalog(&offline, Some(stored));
        let refuse = |refused: bool| {
            cluster.update(|s| {
                s.forbidden_in_namespaces.clear();
                s.forbidden_in_namespaces
                    .extend(refused.then(|| "configmaps".to_owned()));
            });
        };
        let start = Instant::now();
        refuse(true);
        assert!(restarted.current(start, second(1)).await.snapshot.is_none());
        refuse(false);
        let now = restarted.current(start + RETRY_FIRST, second(2)).await;
        assert!(now.snapshot.is_some());
    }

    #[tokio::test]
    async fn without_network_the_snapshot_kept_is_used_and_the_error_named() {
        let fake = Fake::new();
        let kept = catalog(&fake, None);
        let start = Instant::now();
        kept.current(start, second(0)).await;
        *fake.down.lock().unwrap() = true;
        let now = after_the_read(&kept, start + FRESH, second(1)).await;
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

    #[tokio::test(start_paused = true)]
    async fn restoring_the_binding_saves_an_unchanged_catalog() {
        let cluster = Arc::new(zeabur_kube::memory::MemoryCluster::new(
            zeabur_kube::memory::State::default(),
        ));
        cluster.update(|state| state.forbid_everything = true);
        let online = catalog(
            &Fake::new(),
            Some(Arc::<zeabur_kube::memory::MemoryCluster>::clone(&cluster)),
        );
        let start = Instant::now();
        assert!(online.current(start, second(0)).await.snapshot.is_some());
        cluster.update(|state| state.forbid_everything = false);
        tokio::time::advance(FRESH).await;
        after_the_read(&online, start + FRESH, second(1)).await;

        let offline = Fake::new();
        *offline.down.lock().unwrap() = true;
        let restarted = catalog(&offline, Some(cluster));
        assert!(
            restarted
                .current(start + FRESH, second(2))
                .await
                .snapshot
                .is_some()
        );
    }

    #[tokio::test]
    async fn the_cluster_cache_outlives_a_restart() {
        let cluster = memory();
        let fake = Fake::new();
        catalog(&fake, Some(Arc::clone(&cluster)))
            .current(Instant::now(), second(0))
            .await;

        let offline = Fake::new();
        *offline.down.lock().unwrap() = true;
        let offline = catalog(&offline, Some(cluster));
        let now = after_the_read(&offline, Instant::now(), second(1)).await;
        assert_eq!(now.snapshot.unwrap().fetched_at, second(0));
        assert!(now.error.is_some());
    }

    #[tokio::test]
    async fn a_cache_with_templates_offers_none_after_a_restart_with_templates_off() {
        let cluster = memory();
        let cached = |fetch, templates| catalog_of(fetch, Some(Arc::clone(&cluster)), templates);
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
        let cluster = memory();
        let mut old = api::fixture().unwrap();
        old.templates.clear();
        write_cache(cluster.as_ref(), "zeabur", &old).await.unwrap();

        let catalog = catalog_of(Ok(Arc::new(Fixture::default())), Some(cluster), true);
        let now = after_the_read(&catalog, Instant::now(), second(1)).await;
        assert_eq!(now.error, None);
        assert!(now.templates.template("ghost").is_ok());
    }

    #[tokio::test]
    async fn a_cached_file_that_did_not_read_is_read_again_after_a_restart() {
        let cluster = memory();
        let fake = Fake::new();
        let mut listed = api::index(&fake.index.lock().unwrap()).unwrap();
        listed.templates.clear();
        let unread = api::Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), Err("too new".to_owned()))]),
            ..api::Fetched::default()
        };
        let old = Snapshot::assemble(listed, unread, None, second(0)).unwrap();
        write_cache(cluster.as_ref(), "zeabur", &old).await.unwrap();

        let catalog = catalog(&fake, Some(cluster));
        let now = after_the_read(&catalog, Instant::now(), second(1)).await;
        let snapshot = now.snapshot.unwrap();
        assert!(snapshot.problems.is_empty());
        assert!(snapshot.components.contains_key("cert-manager"));
    }

    #[tokio::test]
    async fn a_cache_that_cannot_be_written_is_named() {
        let mut state = zeabur_kube::memory::State::default();
        state.forbidden_writes.insert(format!("ConfigMap/{CACHE}"));
        state.review = Some(|_| Box::pin(std::future::ready(Ok(true))));
        let cluster: Arc<dyn Cluster> = Arc::new(zeabur_kube::memory::MemoryCluster::new(state));
        let now = catalog(&Fake::new(), Some(cluster))
            .current(Instant::now(), second(0))
            .await;
        assert!(now.snapshot.is_some());
        assert!(now.cache_error.unwrap().contains(CACHE));
    }
}
