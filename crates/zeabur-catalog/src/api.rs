//! Zeabur Catalog's API [catalog-api]: a [`Snapshot`] of one release, made of the files that
//! `zeabur-catalog-format` types.
//!
//! The API is static JSON at [`DEFAULT_URL`]: `catalog.json` lists each component's and each
//! template's `id` and `sourceDigest`, `components/<id>.json` holds one component, with its
//! measurements, and `templates/<id>.json` one template, with its measurements. A snapshot is
//! `catalog.json` and each file with the digest `catalog.json` lists, so it never mixes two
//! releases. It is the only catalog Zeabur reads: the binary carries none. Nothing here does I/O:
//! `zeabur-api` fetches the files and keeps the snapshot.
//!
//! The path names the API's major version (`v1`). Every catalog release on `v1` only adds to it
//! [catalog-api], so Zeabur reads any of them and leaves out the fields it does not know. A file
//! that does not decode is kept as a problem with its id ([`Snapshot::problems`],
//! [`Snapshot::template_problems`]), not left out.
//!
//! [catalog-api]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/releases.mdx

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Write as _};

use serde::{Deserialize, Serialize};
pub use zeabur_catalog_format::api::{ComponentFile, Entry, Index, TemplateFile};
use zeabur_catalog_format::common::{Mode, Profile, Reference};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::kernel::dns::is_dns_label;

/// Where the API is when no mirror is set.
pub const DEFAULT_URL: &str = "https://oss-catalog.zeabur.com/v1/";

/// The largest file Zeabur reads from the API.
pub const MAX_FILE: usize = 1 << 20;

/// Why a file or a snapshot cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// A file does not parse.
    #[error("Zeabur Catalog, {file}: {message}")]
    Parse {
        /// The file.
        file: String,
        /// Why.
        message: String,
    },
    /// A file (`components/<id>.json`, `templates/<id>.json`) is not the one `catalog.json`
    /// lists: the fetch spanned two releases.
    #[error("Zeabur Catalog, {0} is not the file catalog.json lists")]
    Mismatch(String),
    /// A component or template is listed with an id that is not a DNS label.
    #[error("Zeabur Catalog lists the id {0:?}")]
    BadId(String),
    /// The cached snapshot does not decode.
    #[error("the cached Zeabur Catalog does not read: {0}")]
    Cache(String),
}

/// Reads `catalog.json`.
///
/// # Errors
///
/// It does not parse, or lists an id that is not a DNS label.
pub fn index(bytes: &[u8]) -> Result<Index, ApiError> {
    let index: Index = serde_json::from_slice(bytes).map_err(|e| ApiError::Parse {
        file: "catalog.json".to_owned(),
        message: e.to_string(),
    })?;
    let listed = index.components.iter().chain(&index.templates);
    if let Some(bad) = listed.clone().find(|c| !is_dns_label(&c.id)) {
        return Err(ApiError::BadId(bad.id.clone()));
    }
    Ok(index)
}

/// A file as listed: decoded, or why it does not decode.
pub type Decoded<T = ComponentFile> = Result<T, String>;

/// Reads `components/<id>.json` and checks it is the file `index` lists. A file that is the one
/// listed but does not decode with the catalog's types is `Ok(Err(why))`.
///
/// # Errors
///
/// It is no JSON object with an `id` and a `sourceDigest`, or its id or digest is not the one
/// listed.
pub fn component(index: &Index, id: &str, bytes: &[u8]) -> Result<Decoded, ApiError> {
    listed_file(
        &index.components,
        &format!("components/{id}.json"),
        id,
        bytes,
    )
}

/// Reads `templates/<id>.json` as [`component`] reads a component file.
///
/// # Errors
///
/// As [`component`].
pub fn template(index: &Index, id: &str, bytes: &[u8]) -> Result<Decoded<TemplateFile>, ApiError> {
    listed_file(&index.templates, &format!("templates/{id}.json"), id, bytes)
}

fn listed_file<T: serde::de::DeserializeOwned>(
    listed: &[Entry],
    file: &str,
    id: &str,
    bytes: &[u8],
) -> Result<Decoded<T>, ApiError> {
    let entry: Entry = serde_json::from_slice(bytes).map_err(|e| ApiError::Parse {
        file: file.to_owned(),
        message: e.to_string(),
    })?;
    let listed = listed
        .iter()
        .any(|c| c.id == id && c.id == entry.id && c.source_digest == entry.source_digest);
    if !listed {
        return Err(ApiError::Mismatch(file.to_owned()));
    }
    Ok(serde_json::from_slice(bytes).map_err(|e| e.to_string()))
}

/// The profile named `name` (`single-node`).
#[must_use]
pub fn profile(name: &str) -> Option<Profile> {
    Profile::ALL.into_iter().find(|p| p.as_str() == name)
}

/// One catalog release as Zeabur read it: `catalog.json` and every file it lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// `catalog.json`.
    pub index: Index,
    /// The component files that decode, by id.
    pub components: BTreeMap<String, ComponentFile>,
    /// Why each listed component file that does not decode does not, by id.
    #[serde(default)]
    pub problems: BTreeMap<String, String>,
    /// The template files that decode, by id.
    #[serde(default)]
    pub templates: BTreeMap<String, TemplateFile>,
    /// Why each listed template file that does not decode does not, by id.
    #[serde(default)]
    pub template_problems: BTreeMap<String, String>,
    /// When it was fetched.
    pub fetched_at: Timestamp,
}

/// The files fetched for a snapshot, by id.
#[derive(Debug, Default)]
pub struct Fetched {
    /// `components/<id>.json`.
    pub components: BTreeMap<String, Decoded>,
    /// `templates/<id>.json`.
    pub templates: BTreeMap<String, Decoded<TemplateFile>>,
}

/// A file `catalog.json` lists by its digest.
trait Listed: Clone {
    fn digest(&self) -> &str;
}

impl Listed for ComponentFile {
    fn digest(&self) -> &str {
        &self.source_digest
    }
}

impl Listed for TemplateFile {
    fn digest(&self) -> &str {
        &self.source_digest
    }
}

/// The ids of `listed` whose file in `kept` is missing or of another digest.
fn stale<T: Listed>(listed: &[Entry], kept: Option<&BTreeMap<String, T>>) -> Vec<String> {
    listed
        .iter()
        .filter(|c| {
            kept.and_then(|k| k.get(&c.id))
                .is_none_or(|f| f.digest() != c.source_digest)
        })
        .map(|c| c.id.clone())
        .collect()
}

/// Files by id, and why each one that does not decode does not, by id.
type Assembled<T> = (BTreeMap<String, T>, BTreeMap<String, String>);

/// The files of `listed`, each from `fetched`, or from `previous` when its digest is unchanged,
/// and why each one that does not decode does not.
fn assemble<T: Listed>(
    listed: &[Entry],
    kind: &str,
    mut fetched: BTreeMap<String, Decoded<T>>,
    previous: Option<&BTreeMap<String, T>>,
) -> Result<Assembled<T>, ApiError> {
    let mut files = BTreeMap::new();
    let mut problems = BTreeMap::new();
    for entry in listed {
        let file = fetched.remove(&entry.id).or_else(|| {
            previous
                .and_then(|p| p.get(&entry.id))
                .filter(|f| f.digest() == entry.source_digest)
                .cloned()
                .map(Ok)
        });
        match file.ok_or_else(|| ApiError::Mismatch(format!("{kind}/{}.json", entry.id)))? {
            Ok(file) => {
                files.insert(entry.id.clone(), file);
            }
            Err(why) => {
                problems.insert(entry.id.clone(), why);
            }
        }
    }
    Ok((files, problems))
}

impl Snapshot {
    /// The files of `index` that a refresh fetches: the component ids, then the template ids.
    /// Every file of another release, as `sourceDigest` does not cover a file's measurements;
    /// in the same release, the files that are missing, of another digest, or did not decode.
    #[must_use]
    pub fn stale(&self, index: &Index) -> (Vec<String>, Vec<String>) {
        let kept = (self.index.catalog == index.catalog).then_some(self);
        (
            stale(&index.components, kept.map(|k| &k.components)),
            stale(&index.templates, kept.map(|k| &k.templates)),
        )
    }

    /// The snapshot `index` lists: each file from `fetched`, or from `previous` when it is of
    /// the same release and its digest is unchanged.
    ///
    /// # Errors
    ///
    /// A file listed is in neither.
    pub fn assemble(
        index: Index,
        fetched: Fetched,
        previous: Option<&Self>,
        fetched_at: Timestamp,
    ) -> Result<Self, ApiError> {
        let previous = previous.filter(|p| p.index.catalog == index.catalog);
        let (components, problems) = assemble(
            &index.components,
            "components",
            fetched.components,
            previous.map(|p| &p.components),
        )?;
        let (templates, template_problems) = assemble(
            &index.templates,
            "templates",
            fetched.templates,
            previous.map(|p| &p.templates),
        )?;
        Ok(Self {
            index,
            components,
            problems,
            templates,
            template_problems,
            fetched_at,
        })
    }

    /// The component that provides `capability` and an install would choose on `profile`
    /// [installers]: the first in id order that is `recommended`, else the first `optional`.
    ///
    /// [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx#install-order
    #[must_use]
    pub fn provider(&self, capability: &str, profile: Profile) -> Option<&ComponentFile> {
        let offering = |mode: Mode| {
            self.components.values().find(|c| {
                c.declaration.capability() == Some(capability)
                    && c.declaration.mode(profile) == mode
            })
        };
        offering(Mode::Recommended).or_else(|| offering(Mode::Optional))
    }

    /// The ids of the components whose `requires` names `id` or its capability.
    #[must_use]
    pub fn needed_by(&self, id: &str) -> BTreeSet<&str> {
        let capability = self
            .components
            .get(id)
            .and_then(|c| c.declaration.capability());
        self.components
            .values()
            .filter(|c| {
                c.declaration.requires.iter().any(|r| match r {
                    Reference::Component(component) => component == id,
                    Reference::Capability(name) => Some(name.as_str()) == capability,
                })
            })
            .map(|c| c.id.as_str())
            .collect()
    }

    /// The snapshot as gzipped JSON, to keep in a ConfigMap.
    ///
    /// # Errors
    ///
    /// Never in practice: writing to memory does not fail.
    pub fn encode(&self) -> Result<Vec<u8>, ApiError> {
        let json = serde_json::to_vec(self).map_err(|e| ApiError::Cache(e.to_string()))?;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&json)
            .and_then(|()| gz.finish())
            .map_err(|e| ApiError::Cache(e.to_string()))
    }

    /// Reads [`Self::encode`]'s bytes.
    ///
    /// # Errors
    ///
    /// They do not decode.
    pub fn decode(bytes: &[u8]) -> Result<Self, ApiError> {
        let mut json = Vec::new();
        flate2::read::GzDecoder::new(bytes)
            .take(16 * MAX_FILE as u64)
            .read_to_end(&mut json)
            .map_err(|e| ApiError::Cache(e.to_string()))?;
        serde_json::from_slice(&json).map_err(|e| ApiError::Cache(e.to_string()))
    }
}

/// The API of the Zeabur Catalog release in `flake.lock` (`ZEABUR_CATALOG_API`, set by the dev
/// shell): the catalog the tests read. It is read when called, so no build embeds it.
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

    fn second(n: i64) -> Timestamp {
        Timestamp::from_second(n).unwrap()
    }

    const INDEX: &[u8] = include_bytes!("../tests/api/catalog.json");
    const CERT_MANAGER: &[u8] = include_bytes!("../tests/api/cert-manager.json");

    fn only_cert_manager() -> Index {
        let mut index = index(INDEX).unwrap();
        index.components.retain(|c| c.id == "cert-manager");
        index.templates.clear();
        index
    }

    #[test]
    fn a_component_file_of_another_release_is_a_mismatch() {
        let mut listed = only_cert_manager();
        assert!(matches!(
            component(&listed, "cert-manager", CERT_MANAGER),
            Ok(Ok(_))
        ));
        listed.components[0].source_digest = "sha256:0".to_owned();
        assert_eq!(
            component(&listed, "cert-manager", CERT_MANAGER),
            Err(ApiError::Mismatch(
                "components/cert-manager.json".to_owned()
            ))
        );
        // A file served under another id.
        assert!(component(&only_cert_manager(), "traefik", CERT_MANAGER).is_err());
    }

    #[test]
    fn a_refresh_fetches_only_changed_files_and_keeps_the_rest() {
        let listed = only_cert_manager();
        let file = component(&listed, "cert-manager", CERT_MANAGER).unwrap();
        let fetched = Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), file)]),
            ..Fetched::default()
        };
        let first = Snapshot::assemble(listed.clone(), fetched, None, second(0)).unwrap();
        assert_eq!(first.stale(&listed).0, Vec::<String>::new());

        let again = Snapshot::assemble(listed.clone(), Fetched::default(), Some(&first), second(1));
        assert_eq!(again.unwrap().components, first.components);

        let mut changed = listed;
        changed.components[0].source_digest = "sha256:1".to_owned();
        assert_eq!(first.stale(&changed).0, ["cert-manager"]);
        assert_eq!(
            Snapshot::assemble(changed, Fetched::default(), Some(&first), second(2)),
            Err(ApiError::Mismatch(
                "components/cert-manager.json".to_owned()
            ))
        );
    }

    #[test]
    fn a_new_release_fetches_every_file_again_for_its_measurements() {
        let listed = only_cert_manager();
        let file = component(&listed, "cert-manager", CERT_MANAGER).unwrap();
        let fetched = Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), file)]),
            ..Fetched::default()
        };
        let first = Snapshot::assemble(listed.clone(), fetched, None, second(0)).unwrap();

        // The same digest, as only `measurements/` changed.
        let mut next = listed;
        next.catalog.version = "9.9.9".to_owned();
        assert_eq!(first.stale(&next).0, ["cert-manager"]);
        let mut measured = first.components["cert-manager"].clone();
        measured.measurements.clear();
        let fetched = Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), Ok(measured.clone()))]),
            ..Fetched::default()
        };
        let again = Snapshot::assemble(next.clone(), fetched, Some(&first), second(1)).unwrap();
        assert_eq!(again.components["cert-manager"], measured);
        assert_eq!(
            Snapshot::assemble(next, Fetched::default(), Some(&first), second(2)),
            Err(ApiError::Mismatch(
                "components/cert-manager.json".to_owned()
            ))
        );
    }

    #[test]
    fn a_snapshot_survives_the_cache() {
        let listed = only_cert_manager();
        let file = component(&listed, "cert-manager", CERT_MANAGER).unwrap();
        let fetched = Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), file)]),
            ..Fetched::default()
        };
        let snapshot = Snapshot::assemble(listed, fetched, None, second(0)).unwrap();
        let bytes = snapshot.encode().unwrap();
        assert_eq!(Snapshot::decode(&bytes).unwrap(), snapshot);
        assert!(matches!(
            Snapshot::decode(b"not gzip"),
            Err(ApiError::Cache(_))
        ));
    }

    #[test]
    fn a_listed_file_that_does_not_decode_is_a_problem_with_its_id() {
        let listed = only_cert_manager();
        let mut file: serde_json::Value = serde_json::from_slice(CERT_MANAGER).unwrap();
        file["declaration"]["releases"] = "not a list".into();
        let bytes = serde_json::to_vec(&file).unwrap();
        let read = component(&listed, "cert-manager", &bytes).unwrap();
        let fetched = Fetched {
            components: BTreeMap::from([("cert-manager".to_owned(), read)]),
            ..Fetched::default()
        };
        let snapshot = Snapshot::assemble(listed.clone(), fetched, None, second(0)).unwrap();
        assert!(snapshot.components.is_empty());
        assert!(snapshot.problems["cert-manager"].contains("expected a sequence"));
        // A refresh of the same release asks for it again.
        assert_eq!(snapshot.stale(&listed).0, ["cert-manager"]);
    }

    #[test]
    fn the_fixture_holds_templates_with_their_measurements_and_survives_the_cache() {
        let snapshot = fixture().unwrap();
        assert!(snapshot.problems.is_empty() && snapshot.template_problems.is_empty());
        let ghost = &snapshot.templates["ghost"];
        assert!(crate::measured::idle(&ghost.measurements).is_some());
        assert!(ghost.readmes.iter().any(|l| l == "en"));
        assert_eq!(snapshot.stale(&snapshot.index), (Vec::new(), Vec::new()));
        assert_eq!(
            Snapshot::decode(&snapshot.encode().unwrap()).unwrap(),
            snapshot
        );
    }

    #[test]
    fn a_template_file_of_another_release_is_a_mismatch() {
        let snapshot = fixture().unwrap();
        let ghost = serde_json::to_vec(&snapshot.templates["ghost"]).unwrap();
        assert!(matches!(
            template(&snapshot.index, "ghost", &ghost),
            Ok(Ok(_))
        ));
        let mut listed = snapshot.index;
        listed.templates.retain(|t| t.id == "ghost");
        listed.templates[0].source_digest = "h1:0".to_owned();
        assert_eq!(
            template(&listed, "ghost", &ghost),
            Err(ApiError::Mismatch("templates/ghost.json".to_owned()))
        );
    }

    #[test]
    fn an_id_that_is_not_a_dns_label_is_refused() {
        let text = String::from_utf8(INDEX.to_vec()).unwrap().replacen(
            "\"cert-manager\"",
            "\"../etc\"",
            1,
        );
        assert!(matches!(index(text.as_bytes()), Err(ApiError::BadId(_))));
    }
}
