//! `GET /api/v1/cluster/backups/{backup}/download`: a Velero backup's contents, streamed as a
//! file.
//!
//! Restore plans read the backup through the same path: its list of objects (`resource_list`), and
//! the routes and Namespaces in its archive (`routes`, `namespaces`).
//!
//! As the person, Zeabur creates a `DownloadRequest` for the backup's contents or its list and
//! waits until Velero signs a URL for it [velero-download]. That URL expires after ten minutes,
//! and Velero deletes the request after it expires. Zeabur fetches it from the location's
//! endpoint, with the location's customer key when it encrypts with one ([`super::object_store`]),
//! and trusts the CA the location names (`caCertRef`) on top of its own.
//! The contents are Velero's archive of the objects of the backup, as `velero backup download`
//! saves it; the files of volumes are in the location's Kopia repository, not in it. The list is
//! what `velero backup describe --details` prints, gzipped JSON [velero-describe].
//!
//! [velero-download]: https://velero.io/docs/v1.17/api-types/downloadrequest/
//! [velero-describe]: https://github.com/vmware-tanzu/velero/blob/v1.17.0/pkg/cmd/util/downloadrequest/downloadrequest.go

use std::collections::BTreeMap;
use std::io::Read as _;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, header};
use axum::response::Response;
use serde::de::DeserializeOwned;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
use zeabur_kube::{Cluster, ClusterExt as _, ObjectTarget, WriteBody, WriteRequest};
use zeabur_modules::backups::Outcome;
use zeabur_modules::velero::cluster::Download;
use zeabur_modules::velero::crd::{Backup, BackupStorageLocation};
use zeabur_modules::velero::{self, cluster as v};

use super::backups::{GROUP, location_of, locations, not_installed, typed};
use super::object_store::{authority, customer_key_headers, fetched};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::Path;
use crate::handlers::{AppState, Person};

/// How long Velero may take to sign the URL.
const SIGNING: Duration = Duration::from_secs(30);
/// The time before the first read of the request; it doubles after each one, up to
/// [`LONGEST_WAIT`]. A search of deleted projects waits for several requests at once.
const FIRST_WAIT: Duration = Duration::from_millis(100);
/// The longest time between two reads of the request.
const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// The most bytes read of a backup's list of objects, unpacked.
const LIST_BYTES: usize = 16 << 20;
/// The most bytes read of a backup's archive, packed and unpacked.
const ARCHIVE_BYTES: usize = 512 << 20;

fn bad_gateway(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Unavailable, detail))
}

/// A setting of the location's object store plugin, as `spec.config` holds it.
fn setting<'a>(location: &'a BackupStorageLocation, key: &str) -> Option<&'a str> {
    location.spec.config.as_ref()?.get(key).map(String::as_str)
}

/// The hosts the location's URLs may name: its endpoint and the public URL it signs with.
fn location_hosts(location: &BackupStorageLocation) -> Vec<String> {
    let mut hosts: Vec<String> = ["s3Url", "publicUrl"]
        .iter()
        .filter_map(|key| setting(location, key))
        .filter_map(authority)
        .collect();
    hosts.dedup();
    hosts
}

/// The URL Velero signs for the `DownloadRequest` `name`: read by name until it is there, as
/// `velero backup download` does [velero-poll].
///
/// [velero-poll]: https://github.com/vmware-tanzu/velero/blob/v1.17.0/pkg/cmd/util/downloadrequest/downloadrequest.go#L103-L117
async fn signed_url(
    cluster: &dyn Cluster,
    request: &ObjectTarget,
    namespace: &str,
    name: &str,
) -> Result<String, ApiError> {
    let resource = request.resource();
    let signed = async {
        let mut wait = FIRST_WAIT;
        loop {
            tokio::time::sleep(wait).await;
            let found = cluster
                .get_object(&resource, Some(namespace), name)
                .await
                .map_err(|e| {
                    read_problem(
                        e,
                        &format!("DownloadRequest {name} in {namespace}"),
                        get_read(GROUP, "downloadrequests", Some(namespace), name),
                    )
                })?
                .ok_or_else(not_installed)?;
            // A request whose status does not read fails here, not at the timeout.
            if let Some((url, _)) = v::download_url(&typed(found)?) {
                return Ok(url);
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    };
    tokio::time::timeout(SIGNING, signed)
        .await
        .unwrap_or_else(|_elapsed| {
            Err(bad_gateway(
                "Velero did not prepare the download in time; check that its server runs."
                    .to_owned(),
            ))
        })
}

/// The headers that read objects the location encrypts with a customer key, read as the person;
/// none when it does not.
async fn customer_key(
    cluster: &dyn Cluster,
    namespace: &str,
    location: &BackupStorageLocation,
) -> Result<Vec<(HeaderName, HeaderValue)>, ApiError> {
    let Some((secret, key)) =
        setting(location, "customerKeyEncryptionSecret").and_then(|s| s.split_once('/'))
    else {
        return Ok(Vec::new());
    };
    secret_value(cluster, namespace, secret, key)
        .await
        .map(|value| customer_key_headers(&value))
}

/// The PEM CA certificates that Velero trusts for `location`, read as the person; `None` when the
/// location names none.
async fn store_ca(
    cluster: &dyn Cluster,
    namespace: &str,
    location: &BackupStorageLocation,
) -> Result<Option<Vec<u8>>, ApiError> {
    let Some(ca) = &location.spec.object_storage.ca_cert_ref else {
        return Ok(None);
    };
    secret_value(cluster, namespace, &ca.name, &ca.key)
        .await
        .map(Some)
}

/// `key` of the Secret `secret`, read as the person.
async fn secret_value(
    cluster: &dyn Cluster,
    namespace: &str,
    secret: &str,
    key: &str,
) -> Result<Vec<u8>, ApiError> {
    cluster
        .reveal_secret(namespace, secret)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("Secret {secret} in {namespace}"),
                get_read("", "secrets", Some(namespace), secret),
            )
        })?
        .remove(key)
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("Secret {secret} has no key {key:?}, so the backup cannot be read."),
            ))
        })
}

/// The name of a new `DownloadRequest`: the backup, the second and a random tail, so that two
/// downloads in one second do not collide.
fn request_name(
    backup: &str,
    now: &zeabur_kube::k8s_openapi::jiff::Timestamp,
) -> Result<String, ApiError> {
    let [a, b, c] = zeabur_core::crypto::random::<3>().map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "The system random number generator failed, so Zeabur could not name the download.",
        ))
    })?;
    let at = now.strftime("%Y%m%d%H%M%S").to_string();
    let tail = u32::from_be_bytes([0, a, b, c]);
    Ok(format!("{}-{tail:06x}", v::backup_name(backup, &at)))
}

/// `what` of `backup`, fetched as the person: Zeabur creates a `DownloadRequest` in Velero's
/// namespace and reads the location's customer key and CA. No URL or key leaves this function.
pub(crate) async fn fetch(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
    what: Download,
) -> Result<axum::body::Body, ApiError> {
    let namespace = super::backups::installed_velero(cluster).await?;
    let locations = locations(cluster, &namespace)
        .await?
        .ok_or_else(not_installed)?;
    let namespace = namespace.as_str();
    let stored: Backup = cluster
        .find_object(&velero::BACKUPS.resource(), Some(namespace), backup)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("backup {backup}"),
                get_read(GROUP, "backups", Some(namespace), backup),
            )
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("Velero has no backup {backup:?}."),
            ))
        })
        .and_then(typed)?;
    let view = v::backup(&stored, &BTreeMap::new(), &[]);
    if !matches!(view.outcome, Outcome::Succeeded | Outcome::PartiallyFailed) {
        return Err(ApiError::from(Problem::new(
            Kind::Invalid,
            format!("Backup {backup} has not finished, so it cannot be read."),
        )));
    }
    let location = location_of(&stored, &locations)?;

    let name = request_name(backup, &(state.clock)())?;
    let request = v::DOWNLOAD_REQUESTS.resource().target(namespace, &name);
    cluster
        .write(&WriteRequest {
            target: request.clone(),
            body: WriteBody::Create(super::backups::value(&v::download_request(
                namespace, &name, backup, what,
            ))?),
            dry_run: false,
        })
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("DownloadRequest {name} in {namespace}"),
                Denied::new("create", GROUP, "downloadrequests", Some(namespace), None),
            )
        })?;
    let url = signed_url(cluster, &request, namespace, &name).await?;
    let allowed = location_hosts(location);
    let host = authority(&url).unwrap_or_default();
    // AWS S3 itself: no endpoint is set, and the URL names an amazonaws.com host.
    let aws = allowed.is_empty() && host.ends_with(".amazonaws.com");
    if !aws && !allowed.contains(&host) {
        return Err(bad_gateway(format!(
            "Velero signed a URL for {host}, which is not the location's endpoint."
        )));
    }
    let headers = customer_key(cluster, namespace, location).await?;
    let own_ca = store_ca(cluster, namespace, location)
        .await?
        .map(|ca| state.store.trusting(&ca));
    fetched(
        own_ca.as_ref().unwrap_or(&state.store),
        &url,
        headers,
        "The backup location",
        "for the backup's contents",
    )
    .await
}

/// The first `limit` bytes of `body`; a problem when it holds more.
async fn collected(body: axum::body::Body, limit: usize) -> Result<bytes::Bytes, ApiError> {
    http_body_util::BodyExt::collect(http_body_util::Limited::new(body, limit))
        .await
        .map(http_body_util::Collected::to_bytes)
        .map_err(|e| bad_gateway(format!("The backup could not be read: {e}")))
}

/// The objects of `backup` as Velero listed them: `group/version/Kind` to `namespace/name`.
pub(crate) async fn resource_list(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
) -> Result<BTreeMap<String, Vec<String>>, ApiError> {
    let body = fetch(state, cluster, backup, Download::BackupResourceList).await?;
    let packed = collected(body, LIST_BYTES).await?;
    tokio::task::spawn_blocking(move || {
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(packed.as_ref())
            .take(LIST_BYTES as u64)
            .read_to_end(&mut text)
            .map_err(|e| e.to_string())?;
        serde_json::from_slice(&text).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())
    .flatten()
    .map_err(|e| {
        bad_gateway(format!(
            "Velero's list of backup {backup} could not be read: {e}"
        ))
    })
}

/// The routes of `namespace` in `backup`'s archive, each once.
pub(crate) async fn routes(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
    namespace: &str,
) -> Result<Vec<v::Route>, ApiError> {
    let folder = format!("namespaces/{namespace}/");
    archived(state, cluster, backup, move |resource, rest| {
        if !v::ROUTES.contains(&resource) {
            return None;
        }
        let name = rest.strip_prefix(&folder)?.strip_suffix(".json")?;
        Some(format!("{resource}/{name}"))
    })
    .await
}

/// The Namespace objects in `backup`'s archive whose names are in `names`, each once.
pub(crate) async fn namespaces(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
    names: Vec<String>,
) -> Result<Vec<Namespace>, ApiError> {
    archived(state, cluster, backup, move |resource, rest| {
        if resource != "namespaces" {
            return None;
        }
        let name = rest.strip_prefix("cluster/")?.strip_suffix(".json")?;
        names.iter().any(|n| n == name).then(|| name.to_owned())
    })
    .await
}

/// The objects of `backup`'s archive that `pick` keys, each once by its key, as `T`.
///
/// Velero writes an object at `resources/<resource.group>/namespaces/<namespace>/<name>.json`,
/// or at `resources/<resource.group>/cluster/<name>.json` for a cluster-scoped one, and again
/// under the folder of its preferred version [velero-layout]. `pick` gets `<resource.group>` and
/// the rest of the path without that folder.
///
/// [velero-layout]: https://velero.io/docs/v1.17/output-file-format/
async fn archived<T: DeserializeOwned + Send + 'static>(
    state: &AppState,
    cluster: &dyn Cluster,
    backup: &str,
    pick: impl Fn(&str, &str) -> Option<String> + Send + 'static,
) -> Result<Vec<T>, ApiError> {
    let body = fetch(state, cluster, backup, Download::BackupContents).await?;
    let packed = collected(body, ARCHIVE_BYTES).await?;
    tokio::task::spawn_blocking(move || objects_in(&packed, ARCHIVE_BYTES as u64, &pick))
        .await
        .map_err(|e| e.to_string())
        .flatten()
        .map_err(|e| {
            bad_gateway(format!(
                "The archive of backup {backup} could not be read: {e}"
            ))
        })
}

/// The objects that `pick` keys in the gzipped archive `packed`; an error when it unpacks to more
/// than `limit` bytes.
///
/// An archive that ends between two entries reads as complete, so one byte past the limit is read:
/// it tells an archive that was cut from one that ends there.
fn objects_in<T: DeserializeOwned>(
    packed: &[u8],
    limit: u64,
    pick: &impl Fn(&str, &str) -> Option<String>,
) -> Result<Vec<T>, String> {
    let mut unpacked = flate2::read::GzDecoder::new(packed).take(limit.saturating_add(1));
    let found = objects_of(&mut unpacked, pick);
    if unpacked.limit() == 0 {
        return Err(format!("it unpacks to more than {limit} bytes"));
    }
    found
}

fn objects_of<T: DeserializeOwned>(
    unpacked: impl std::io::Read,
    pick: &impl Fn(&str, &str) -> Option<String>,
) -> Result<Vec<T>, String> {
    let mut archive = tar::Archive::new(unpacked);
    let mut found: BTreeMap<String, T> = BTreeMap::new();
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry
            .path()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let Some((resource, rest)) = path
            .strip_prefix("resources/")
            .and_then(|r| r.split_once('/'))
        else {
            continue;
        };
        let rest = match rest.split_once('/') {
            Some((folder, inner)) if folder.ends_with("-preferredversion") => inner,
            _ => rest,
        };
        let Some(key) = pick(resource, rest) else {
            continue;
        };
        let mut text = Vec::new();
        entry.read_to_end(&mut text).map_err(|e| e.to_string())?;
        let object: T = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
        found.insert(key, object);
    }
    Ok(found.into_values().collect())
}

/// A Velero backup's contents, as a `.tar.gz` file. Read and written as the person: creating a
/// `DownloadRequest` in Velero's namespace and reading the location's customer key. No URL or
/// key reaches the answer.
#[utoipa::path(get, path = "/api/v1/cluster/backups/{backup}/download", tag = "cluster",
    operation_id = "downloadClusterBackup",
    params(("backup" = String, Path, description = "The backup")),
    responses((status = 200, description = "Velero's archive of the backup's objects", content_type = "application/gzip"),
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<422>,
              Problems<503>))]
pub(crate) async fn download(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(backup): Path<String>,
) -> Result<Response, ApiError> {
    let contents = fetch(&state, cluster.as_ref(), &backup, Download::BackupContents).await?;
    let mut response = Response::new(contents);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/gzip"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        crate::pods::files::disposition(&format!("{backup}.tar.gz")),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    /// Two objects of one block each, so that each entry takes two blocks of 512 bytes.
    fn archive() -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for name in ["a", "b"] {
            let text = format!("\"{name}\"");
            let mut header = tar::Header::new_ustar();
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            let path = format!("resources/configmaps/namespaces/shop/{name}.json");
            tar.append_data(&mut header, path, text.as_bytes()).unwrap();
        }
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(&tar.into_inner().unwrap()).unwrap();
        packed.finish().unwrap()
    }

    #[test]
    fn an_archive_cut_between_two_objects_is_refused() {
        let read = |limit| {
            objects_in::<String>(&archive(), limit, &|_resource, rest| Some(rest.to_owned()))
        };
        assert_eq!(read(1 << 20).unwrap(), ["a", "b"]);
        assert!(read(1024).unwrap_err().contains("more than 1024 bytes"));
    }
}
