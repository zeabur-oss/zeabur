//! Zeabur Catalog as its API serves it now, for the commands that print what it installs.

use std::sync::Arc;
use std::time::Instant;

use zeabur_api::cluster::catalog::{Catalog, Fetch, Https};
use zeabur_catalog::api::{DEFAULT_URL, Snapshot};
use zeabur_kube::k8s_openapi::jiff::Timestamp;

/// Reads the API at [`DEFAULT_URL`]: the snapshot, and the templates offered when `templates` is
/// set.
///
/// # Errors
///
/// The API cannot be read.
pub(crate) async fn read(
    templates: bool,
) -> Result<(Arc<Snapshot>, Arc<zeabur_catalog::Catalog>), String> {
    let tls = zeabur_http::tls(None)?;
    let fetch: Arc<dyn Fetch> = Arc::new(Https(zeabur_http::Https::new(
        zeabur_http::Reach::Any,
        &tls,
    )));
    let catalog = Arc::new(Catalog::new(
        DEFAULT_URL.to_owned(),
        Ok(fetch),
        None,
        templates,
    ));
    let current = catalog.current(Instant::now(), Timestamp::now()).await;
    match current.snapshot {
        Some(snapshot) => Ok((snapshot, current.templates)),
        None => Err(format!(
            "zeaburctl could not read Zeabur Catalog at {DEFAULT_URL}: {}",
            current.error.unwrap_or_default()
        )),
    }
}
