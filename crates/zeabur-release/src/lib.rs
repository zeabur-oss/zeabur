#![doc = include_str!("../README.md")]
#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "template manifests and RFC 6902 patches have arbitrary Kubernetes schemas"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Maximum decoded size, including the base and overlay.
const MAX_RAW: usize = 8 * 1024 * 1024;
/// Stay below the [Kubernetes Secret limit](https://kubernetes.io/docs/concepts/configuration/secret/#size-limit).
const MAX_SECRET: usize = 1024 * 1024;
/// Wire format stored in the Secret type.
pub const TYPE: &str = "zeabur.com/release.v1";

/// A rejection never includes patch values or raw Secret bytes.
#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum ReleaseError {
    /// Inconsistent identity, version or digest.
    #[error("The release record is missing, invalid or belongs to another installation.")]
    Invalid,
    /// A reviewed version has moved.
    #[error(
        "The release changed or is already being updated. Review its status before continuing."
    )]
    Stale,
    /// No safe replay is possible.
    #[error("The saved overlay no longer matches the template. Review the changed objects.")]
    Conflict,
    /// The payload is too large to persist.
    #[error("The release exceeds the storage limit. Reduce the template or patch size.")]
    Size,
}

/// Stable identity within a project. Display names and the catalog revision are excluded.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    /// Project namespace.
    pub project: String,
    /// Catalog template ID.
    pub template: String,
    /// Installation label.
    pub instance: String,
}
impl Identity {
    /// A bounded, DNS-compatible name for the index.
    #[must_use]
    pub fn name(&self) -> String {
        let mut hash = Sha256::new();
        for part in [&self.project, &self.template, &self.instance] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        format!("zb.release.{:.32}", hex::encode(hash.finalize()))
    }
    /// Name of an immutable revision within this namespace.
    #[must_use]
    pub fn secret(&self, n: u32) -> String {
        format!("{}.v{n}", self.name())
    }
}

/// A rendered snapshot before patching. Generated Secret values are not inputs.
#[derive(Clone, Serialize, Deserialize)]
pub struct Base {
    /// Catalog revision, distinct from the installation revision.
    pub catalog: String,
    /// Rendered template inputs, including references to separately managed Secrets.
    pub inputs: BTreeMap<String, String>,
    /// Optional route.
    pub domain: Option<String>,
    /// Required generated Secret names and keys.
    pub generated: BTreeMap<String, BTreeSet<String>>,
    /// Object identity to rendered object.
    pub objects: BTreeMap<String, Value>,
}

/// A local, per-object JSON Patch overlay. No executable plugins or external resources.
pub type Overlay = BTreeMap<String, Value>;

/// A snapshot recorded before a write attempt.
#[derive(Clone, Serialize, Deserialize)]
pub struct Revision {
    format: u8,
    /// Installation identity.
    id: Identity,
    /// Monotonic attempt number.
    number: u32,
    /// Immutable catalog render.
    base: Base,
    /// User changes, including explicit same-value replacements.
    overlay: Overlay,
    /// Successful revision this restores, if any.
    restored_from: Option<u32>,
    digest: String,
}
/// Digest of the exact bytes stored in the Secret.
#[must_use]
pub fn checksum(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

impl Revision {
    /// Build a candidate, verifying all patches before a cluster write.
    ///
    /// # Errors
    /// Rejects missing targets, unsupported edits and invalid revision numbers.
    pub fn new(
        id: Identity,
        number: u32,
        base: Base,
        overlay: Overlay,
        restored_from: Option<u32>,
    ) -> Result<Self, ReleaseError> {
        if number == 0 || base.objects.is_empty() {
            return Err(ReleaseError::Invalid);
        }
        let mut record = Self {
            format: 1,
            id,
            number,
            base,
            overlay,
            restored_from,
            digest: String::new(),
        };
        record.digest = record.manifest_digest()?;
        Ok(record)
    }
    /// Return the snapshot used for checking immutable object identity.
    #[must_use]
    pub const fn base(&self) -> &Base {
        &self.base
    }

    /// Use the new catalog with the saved overlay, or explicitly restore the old base.
    ///
    /// # Errors
    /// Restoring a different object inventory or generated key set requires manual review.
    pub fn next(self, number: u32, current: Base, restore: bool) -> Result<Self, ReleaseError> {
        if number <= self.number {
            return Err(ReleaseError::Stale);
        }
        if restore
            && (current.generated != self.base.generated
                || !current.objects.keys().eq(self.base.objects.keys()))
        {
            return Err(ReleaseError::Conflict);
        }
        let base = if restore { self.base } else { current };
        Self::new(
            self.id,
            number,
            base,
            self.overlay,
            restore.then_some(self.number),
        )
    }

    fn manifest_digest(&self) -> Result<String, ReleaseError> {
        Ok(checksum(
            &serde_json::to_vec(&self.desired()?).map_err(|_e| ReleaseError::Invalid)?,
        ))
    }
    /// Apply the saved patch set to the recorded base.
    ///
    /// # Errors
    /// A missing object or failed guard rejects the entire overlay.
    pub fn desired(&self) -> Result<BTreeMap<String, Value>, ReleaseError> {
        let mut result = self.base.objects.clone();
        for (key, patch) in &self.overlay {
            if !patch.is_array() {
                return Err(ReleaseError::Invalid);
            }
            let body = result.get_mut(key).ok_or(ReleaseError::Conflict)?;
            *body = compose(body, patch.clone())
                .map_err(|_error| ReleaseError::Conflict)?
                .1;
        }
        Ok(result)
    }
    /// Encode a bounded gzip record.
    ///
    /// # Errors
    /// Refuses oversized input or output.
    pub fn encode(&self) -> Result<Vec<u8>, ReleaseError> {
        let raw = serde_json::to_vec(self).map_err(|_e| ReleaseError::Invalid)?;
        if raw.len() > MAX_RAW {
            return Err(ReleaseError::Size);
        }
        let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(&raw).map_err(|_e| ReleaseError::Invalid)?;
        let bytes = writer.finish().map_err(|_e| ReleaseError::Invalid)?;
        if bytes.len() > MAX_SECRET {
            return Err(ReleaseError::Size);
        }
        Ok(bytes)
    }
    /// Verify the index, format, identity and reconstructed manifest before replay.
    ///
    /// # Errors
    /// Rejects corrupt, mismatched, unsupported or oversized revisions.
    pub fn decode(
        bytes: &[u8],
        id: &Identity,
        number: u32,
        digest: &str,
    ) -> Result<Self, ReleaseError> {
        if bytes.len() > MAX_SECRET || checksum(bytes) != digest {
            return Err(ReleaseError::Invalid);
        }
        let mut raw = Vec::new();
        GzDecoder::new(bytes)
            .take(MAX_RAW as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|_e| ReleaseError::Invalid)?;
        if raw.len() > MAX_RAW {
            return Err(ReleaseError::Size);
        }
        let record: Self = serde_json::from_slice(&raw).map_err(|_e| ReleaseError::Invalid)?;
        if record.format != 1
            || record.number != number
            || &record.id != id
            || record.digest != record.manifest_digest()?
        {
            return Err(ReleaseError::Invalid);
        }
        Ok(record)
    }
}

/// Public, non-sensitive index. Only successful attempts are rollback targets.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Index {
    /// Last successfully applied revision, or zero before first success.
    pub active: u32,
    /// Highest allocated revision including failed attempts.
    pub latest: u32,
    /// Candidate digest while the outcome remains unknown.
    pub pending: Option<String>,
    /// Successful revisions and their compressed digests.
    pub history: BTreeMap<u32, String>,
}
impl Index {
    /// Reserve a fresh number without advancing the active version.
    ///
    /// # Errors
    /// Refuses overlap, stale plans or an exhausted counter.
    pub fn reserve(&mut self, expected: u32, digest: String) -> Result<(), ReleaseError> {
        if self.pending.is_some() || self.active != expected || self.latest < self.active {
            return Err(ReleaseError::Stale);
        }
        self.latest = self.latest.checked_add(1).ok_or(ReleaseError::Stale)?;
        self.pending = Some(digest);
        Ok(())
    }
    /// Publish only after all application writes succeeded.
    ///
    /// # Errors
    /// Refuses to finish another reservation.
    pub fn finish(&mut self, n: u32, success: bool) -> Result<(), ReleaseError> {
        if self.latest != n {
            return Err(ReleaseError::Stale);
        }
        let digest = self.pending.take().ok_or(ReleaseError::Stale)?;
        if success {
            self.active = n;
            self.history.insert(n, digest);
        }
        Ok(())
    }
}

/// Accept [JSON Patch] documents alongside full YAML. Only the rendered object is
/// available to the patch. Never open a path, resolve a URL or execute a plugin.
///
/// [JSON Patch]: https://www.rfc-editor.org/rfc/rfc6902
/// # Errors
/// Returns a field-independent error when a patch cannot apply to the identified object.
pub fn compose(base: &Value, input: Value) -> Result<(Value, Value), String> {
    if !input.is_array() {
        return Ok((base.clone(), input));
    }
    let operations = json_patch::Patch::deserialize(&input)
        .map_err(|_error| "Invalid JSON Patch.".to_owned())?;
    let mut edited = base.clone();
    let mut comparison = base.clone();
    let mut guards = BTreeMap::new();
    if operations.0.len() > 1024 {
        return Err("Split this patch into fewer than 1025 operations.".to_owned());
    }
    for (index, operation) in operations.0.iter().enumerate() {
        use json_patch::PatchOperation;
        let path = operation.path().as_str();
        if path.is_empty() || path.matches('/').count() > 128 {
            return Err("Choose a field within the rendered object.".to_owned());
        }
        // A numeric position is not an identity. Require a successful test of
        // the name on the same item and verify it again after preceding edits.
        if !matches!(operation, PatchOperation::Test(_)) {
            for (offset, _) in path.match_indices('/') {
                let (parent, rest) = path.split_at(offset);
                if edited.pointer(parent).is_some_and(Value::is_array) {
                    let Some((position, _)) = rest.trim_start_matches('/').split_once('/') else {
                        return Err(
                            "Replace the list as a whole to change its membership.".to_owned()
                        );
                    };
                    let name = format!("{parent}/{position}/name");
                    if !guards
                        .get(&name)
                        .is_some_and(|expected| edited.pointer(&name) == Some(expected))
                    {
                        return Err("Test the name before editing an item by index.".to_owned());
                    }
                }
            }
        }
        match operation {
            PatchOperation::Test(test) => {
                if test.value.is_string() && path.ends_with("/name") {
                    guards.insert(path.to_owned(), test.value.clone());
                }
            }
            PatchOperation::Add(_) | PatchOperation::Remove(_) => {}
            PatchOperation::Replace(replace) => {
                // Explicitly replacing a scalar with the current value pins that
                // value. Retain the real base for identity and removal checks.
                let path = replace.path.as_str();
                if let Some(previous) = comparison.pointer_mut(path)
                    && !previous.is_object()
                    && !previous.is_array()
                    && *previous == replace.value
                {
                    *previous = Value::Null;
                }
            }
            PatchOperation::Move(_) | PatchOperation::Copy(_) => {
                return Err("Use add, replace, remove or test in template patches.".to_owned());
            }
        }
        json_patch::patch(&mut edited, std::slice::from_ref(operation))
            .map_err(|_error| format!("Template patch operation {} failed.", index + 1))?;
    }
    Ok((comparison, edited))
}

impl std::fmt::Debug for Base {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Base")
            .field("catalog", &self.catalog)
            .finish_non_exhaustive()
    }
}
impl std::fmt::Debug for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Revision")
            .field("number", &self.number)
            .finish_non_exhaustive()
    }
}
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn identity() -> Identity {
        Identity {
            project: "shop".into(),
            template: "blog".into(),
            instance: "first".into(),
        }
    }
    fn base(cpu: &str) -> Base {
        Base {
            catalog: "v1".into(),
            inputs: BTreeMap::new(),
            domain: None,
            generated: BTreeMap::new(),
            objects: BTreeMap::from([("app".into(), json!({"spec":{"cpu":cpu,"memory":"1Gi"}}))]),
        }
    }
    #[test]
    fn compression_and_replay_preserve_a_pin_across_catalog_versions() {
        let id = identity();
        let patch = BTreeMap::from([(
            "app".into(),
            json!([{"op":"replace","path":"/spec/cpu","value":"1"}]),
        )]);
        let first = Revision::new(id.clone(), 1, base("1"), patch, None).unwrap();
        let bytes = first.encode().unwrap();
        let prior = Revision::decode(&bytes, &id, 1, &checksum(&bytes)).unwrap();
        let upgraded = prior.next(2, base("2"), false).unwrap();
        assert_eq!(upgraded.desired().unwrap()["app"]["spec"]["cpu"], "1");
        assert!(Revision::decode(&bytes, &id, 2, &checksum(&bytes)).is_err());
        assert!(Revision::decode(&bytes, &id, 1, "broken").is_err());
        let other = Identity {
            instance: "second".into(),
            ..id
        };
        assert_ne!(other.name(), first.id.name());
        assert!(Revision::decode(&bytes, &other, 1, &checksum(&bytes)).is_err());
    }
    #[test]
    fn failures_do_not_advance_active_or_reuse_numbers() {
        let mut index = Index::default();
        index.reserve(0, "first".into()).unwrap();
        assert_eq!(index.reserve(0, "race".into()), Err(ReleaseError::Stale));
        index.finish(1, true).unwrap();
        index.reserve(1, "second".into()).unwrap();
        index.finish(2, false).unwrap();
        assert_eq!(index.active, 1);
        assert!(!index.history.contains_key(&2));
        index.reserve(1, "third".into()).unwrap();
        assert_eq!(index.latest, 3);
        assert!(index.finish(2, true).is_err());
    }
    #[test]
    fn rollback_requires_the_same_inventory_and_creates_a_new_revision() {
        let saved = Revision::new(identity(), 1, base("1"), Overlay::new(), None).unwrap();
        let restored = saved.clone().next(3, base("4"), true).unwrap();
        assert_eq!(restored.number, 3);
        assert_eq!(restored.restored_from, Some(1));
        assert_eq!(restored.desired().unwrap()["app"]["spec"]["cpu"], "1");
        let mut other = base("4");
        other.objects.clear();
        assert!(saved.next(3, other, true).is_err());
    }
    #[test]
    fn the_decoded_size_is_bounded() {
        let mut large = base("1");
        large.inputs.insert("large".into(), "x".repeat(MAX_RAW));
        assert_eq!(
            Revision::new(identity(), 1, large, Overlay::new(), None)
                .unwrap()
                .encode(),
            Err(ReleaseError::Size)
        );
    }
}
