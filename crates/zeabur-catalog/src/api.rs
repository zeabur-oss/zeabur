//! Zeabur Catalog's API [catalog-api], as the catalog engine reads it
//! ([`zeabur_catalog_engine::snapshot`]), and the cache Zeabur keeps of a [`Snapshot`].
//!
//! It is the only catalog Zeabur reads: the binary carries none. Nothing here does I/O:
//! `zeabur-api` fetches the files and keeps the snapshot.
//!
//! [catalog-api]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/releases.mdx

use std::io::{Read as _, Write as _};

pub use zeabur_catalog_engine::snapshot::{
    ApiError, DEFAULT_URL, Decoded, Fetched, MAX_FILE, Snapshot, component, index, needed_by,
    template,
};
pub use zeabur_catalog_format::api::{ComponentFile, Entry, Index, TemplateFile};
#[cfg(any(test, feature = "fixture"))]
use zeabur_kube::k8s_openapi::jiff::Timestamp;

/// The cached snapshot does not decode.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the cached Zeabur Catalog does not read: {0}")]
pub struct CacheError(String);

/// `snapshot` as gzipped JSON, to keep in a ConfigMap.
///
/// # Errors
///
/// Never in practice: writing to memory does not fail.
pub fn encode(snapshot: &Snapshot) -> Result<Vec<u8>, CacheError> {
    let json = serde_json::to_vec(snapshot).map_err(|e| CacheError(e.to_string()))?;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&json)
        .and_then(|()| gz.finish())
        .map_err(|e| CacheError(e.to_string()))
}

/// Reads [`encode`]'s bytes.
///
/// # Errors
///
/// They do not decode.
pub fn decode(bytes: &[u8]) -> Result<Snapshot, CacheError> {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(16 * MAX_FILE as u64)
        .read_to_end(&mut json)
        .map_err(|e| CacheError(e.to_string()))?;
    serde_json::from_slice(&json).map_err(|e| CacheError(e.to_string()))
}

/// The API of the Zeabur Catalog release in `flake.lock` (`ZEABUR_CATALOG_API`): the catalog the
/// tests read. It is read when called, so no build embeds it.
///
/// # Errors
///
/// A file is missing or does not read.
#[cfg(any(test, feature = "fixture"))]
pub fn fixture() -> Result<Snapshot, String> {
    let read = fixture_file;
    let index = index(&read("catalog.json")?).map_err(|e| e.to_string())?;
    let mut fetched = Fetched::default();
    for entry in &index.components {
        let file = read(&format!("components/{}.json", entry.id))?;
        let file = component(&index, &entry.id, &file).map_err(|e| e.to_string())?;
        fetched.components.insert(entry.id.clone(), file);
    }
    for entry in &index.templates {
        let file = read(&format!("templates/{}.json", entry.id))?;
        let file = template(&index, &entry.id, &file).map_err(|e| e.to_string())?;
        fetched.templates.insert(entry.id.clone(), file);
    }
    Snapshot::assemble(index, fetched, None, Timestamp::UNIX_EPOCH).map_err(|e| e.to_string())
}

/// The file `name` (`catalog.json`, `components/<id>.json`) of [`fixture`], to serve it as the
/// API does.
///
/// # Errors
///
/// There is no such file.
#[cfg(any(test, feature = "fixture"))]
pub fn fixture_file(name: &str) -> Result<Vec<u8>, String> {
    let dir = std::path::Path::new(env!("ZEABUR_CATALOG_API"));
    std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_holds_templates_with_their_measurements_and_survives_the_cache() {
        let snapshot = fixture().unwrap();
        assert!(snapshot.problems.is_empty() && snapshot.template_problems.is_empty());
        let ghost = &snapshot.templates["ghost"];
        assert!(crate::measured::idle(&ghost.measurements).is_some());
        assert!(ghost.readmes.iter().any(|l| l == "en"));
        assert_eq!(decode(&encode(&snapshot).unwrap()).unwrap(), snapshot);
        assert!(decode(b"not gzip").is_err());
    }
}
