//! What a container's files and volumes show and refuse, for the file browser of `pods/exec`
//! (see the parent module for the commands).
//!
//! The commands run in the container itself. An image without `tar`, `find` or `stat` (a
//! distroless image) is read through Zeabur's debug container for it instead, which mounts the
//! container's volumes at the same paths; the image's own files are not reachable that way.
//!
//! # What is never shown or changed
//!
//! - The files of a Secret volume, a projected volume with a Secret or a service account token, or
//!   a Secrets Store CSI volume: a listing names them without sizes, and neither a download nor a
//!   preview reads them, also through a link. Their values are read in the Secret's editor after
//!   its reveal, which this does not bypass.
//! - `/proc`, `/sys` and `/dev`: the kernel's, not files.
//! - A ConfigMap, Secret, projected or downward API volume, or one mounted read-only, takes no
//!   writes; the ConfigMap's or Secret's editor changes them.
//! - A mount point, `/` and a folder holding a mount point cannot be renamed or deleted: `rm -r`
//!   would follow into the volume.
//!
//! An action on a file looks at where the path and the mounts really are, links followed
//! ([`Scope::locate`]).
//!
//! A folder that holds a mount point is neither copied nor downloaded whole: that could reach into
//! a Secret volume mounted below it.
//!
//! The limits are [`MAX_ENTRIES`], [`MAX_TRANSFER`] and [`MAX_PREVIEW`].

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{KeyToPath, Pod, Volume};
use serde::Serialize;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};

use super::{
    Entry, EntryKind, FileError, FilePath, Found, Listing, Target, real_paths, resolve, stat_all,
};

/// The most entries a listing returns; a larger folder says how many it has.
pub const MAX_ENTRIES: usize = 1000;
/// The largest file downloaded or uploaded, in bytes.
pub const MAX_TRANSFER: u64 = 100_000_000;
/// The most files a search returns.
pub const MAX_MATCHES: usize = 500;
/// The most bytes a copy, or a move between two mounts, takes.
pub const MAX_COPY: u64 = 1_000_000_000;
/// The largest file shown as text, in bytes.
pub const MAX_PREVIEW: u64 = 1_000_000;

/// Paths that are the kernel's.
const KERNEL: [&str; 3] = ["/proc", "/sys", "/dev"];

/// What a mount is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum FileMountKind {
    /// A `PersistentVolumeClaim`.
    Claim,
    /// A ConfigMap.
    ConfigMap,
    /// A Secret, or anything else that carries credentials.
    Secret,
    /// Scratch space: an `emptyDir` or a generic ephemeral volume.
    EmptyDir,
    /// The image's own files, at `/`.
    Image,
    /// Another kind of volume (`hostPath`, NFS, downward API, …).
    Other,
}

/// When a mount's files go away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum FileLost {
    /// When the replica is replaced.
    Replaced,
    /// When the container restarts.
    Restart,
}

/// A place in the container's file system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileMount {
    /// Where it is mounted.
    pub path: String,
    /// What it is.
    pub kind: FileMountKind,
    /// The volume's name in the pod; absent for the image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    /// The claim, ConfigMap or Secret behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// Writes are refused.
    pub read_only: bool,
    /// The part of the volume mounted, from the mount's `subPath` or `subPathExpr`: a ConfigMap's
    /// or Secret's key, or a folder of a claim. Absent when the whole volume is mounted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_path: Option<String>,
    /// The key of `object` each file of the volume is made of, by the file's path in the volume.
    /// Absent when every key is a file under its own name. A file that is not listed is made of
    /// something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<BTreeMap<String, String>>,
    /// What is mounted is one file, not a folder: a ConfigMap's key mounted with `subPath`, say.
    /// The container says so; `false` while its files are not reached (`reader`).
    pub file: bool,
    /// When its files go away; absent when they stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<FileLost>,
}

/// How the files are reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum FileReaderKind {
    /// Through the container itself.
    Container,
    /// Through Zeabur's debug container (`via`), which mounts the same volumes; the image's own
    /// files are out of reach.
    DebugContainer,
    /// Not at all: the image has no `tar`, and no debug container mounts its volumes yet.
    None,
    /// Not until the container runs (`reason`); its mounts still come from the pod's spec.
    NotRunning,
}

/// How the files are reached, and what is missing when they are not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileReader {
    /// How.
    pub kind: FileReaderKind,
    /// The debug container to pass as `via`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// For `none`: whether the person may add a debug container (`patch` on
    /// `pods/ephemeralcontainers`); absent when the cluster would not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_add_debug_container: Option<bool>,
    /// For `notRunning`: why, from the container's status (`CrashLoopBackOff`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The limits of this server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileLimits {
    /// The most entries a listing returns.
    pub entries: usize,
    /// The largest download or upload, in bytes.
    pub transfer: u64,
    /// The largest text preview, in bytes.
    pub preview: u64,
}

/// A container's mounts and how its files are reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Files {
    /// The pod.
    pub pod: String,
    /// The container.
    pub container: String,
    /// Its mounts, by path, the image's last.
    pub mounts: Vec<FileMount>,
    /// The folder the program starts in, links resolved; absent when neither the container nor
    /// the pod's spec says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    /// How the files are reached.
    pub reader: FileReader,
    /// The limits.
    pub limits: FileLimits,
}

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum FileEntryType {
    /// A file.
    File,
    /// A folder.
    Directory,
    /// A link whose target does not exist.
    BrokenLink,
    /// A device, socket or pipe.
    Other,
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// Its name.
    pub name: String,
    /// What it is, or what its link points to.
    #[serde(rename = "type")]
    pub kind: FileEntryType,
    /// It is a symbolic link.
    pub link: bool,
    /// Size in bytes for regular files outside Secret volumes. Links omit the size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// When it was last modified, in seconds since 1970.
    pub modified: i64,
}

/// A folder's entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileList {
    /// The folder.
    pub path: String,
    /// Its first entries by name, folders first, at most `limits.entries`.
    pub items: Vec<FileEntry>,
    /// How many entries it has (that match `filter`).
    pub total_size: usize,
    /// It has more names than Zeabur reads; `totalSize` counts those read.
    pub more: bool,
}

/// One entry a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileMatch {
    /// The folder it is in.
    pub folder: String,
    /// The entry.
    pub entry: FileEntry,
}

/// What a search found below a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileMatches {
    /// The folder searched.
    pub path: String,
    /// The entries, folders first, then by name.
    pub items: Vec<FileMatch>,
    /// The search stopped at a limit of time or number, so there may be more.
    pub more: bool,
}

/// A file shown as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    /// The file, links resolved.
    pub path: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its text; absent when it is not text or larger than `limits.preview`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Larger than `limits.preview`.
    pub too_large: bool,
}
/// What a volume of the pod's `spec.volumes` is, and the object behind it.
fn classify(volume: Option<&Volume>) -> (FileMountKind, Option<String>, bool) {
    let Some(volume) = volume else {
        return (FileMountKind::Other, None, false);
    };
    let named = |name: &String| Some(name.clone()).filter(|n| !n.is_empty());
    if let Some(claim) = &volume.persistent_volume_claim {
        return (
            FileMountKind::Claim,
            named(&claim.claim_name),
            claim.read_only == Some(true),
        );
    }
    if let Some(secret) = &volume.secret {
        return (FileMountKind::Secret, secret.secret_name.clone(), true);
    }
    if let Some(config) = &volume.config_map {
        return (FileMountKind::ConfigMap, named(&config.name), true);
    }
    if let Some(projected) = &volume.projected {
        let sources = projected.sources.as_deref().unwrap_or_default();
        let secret = sources
            .iter()
            .find_map(|s| s.secret.as_ref().and_then(|s| named(&s.name)));
        let credentials = secret.is_some()
            || sources.iter().any(|s| {
                s.service_account_token.is_some()
                    || s.cluster_trust_bundle.is_some()
                    || s.pod_certificate.is_some()
            });
        if credentials {
            return (FileMountKind::Secret, secret, true);
        }
        let config = sources
            .iter()
            .find_map(|s| s.config_map.as_ref().and_then(|c| named(&c.name)));
        return (FileMountKind::ConfigMap, config, true);
    }
    if volume
        .csi
        .as_ref()
        .is_some_and(|c| c.driver == "secrets-store.csi.k8s.io")
    {
        (FileMountKind::Secret, None, true)
    } else if volume.empty_dir.is_some() || volume.ephemeral.is_some() {
        (FileMountKind::EmptyDir, None, false)
    } else {
        (FileMountKind::Other, None, volume.downward_api.is_some())
    }
}

/// The key of the volume's ConfigMap or Secret each file is made of, by path; `None` when every key
/// is a file under its own name.
fn items_of(volume: Option<&Volume>) -> Option<BTreeMap<String, String>> {
    let by_path = |items: &Vec<KeyToPath>| {
        items
            .iter()
            .map(|item| (item.path.clone(), item.key.clone()))
            .collect()
    };
    let volume = volume?;
    if let Some(secret) = &volume.secret {
        return secret.items.as_ref().map(by_path);
    }
    if let Some(config) = &volume.config_map {
        return config.items.as_ref().map(by_path);
    }
    // Several sources write to one folder and a later one replaces the files of an earlier one, so
    // the object of a file is known only when there is one source.
    let [source] = volume.projected.as_ref()?.sources.as_deref()? else {
        return Some(BTreeMap::new());
    };
    let secret = source.secret.as_ref().and_then(|s| s.items.as_ref());
    let config = source.config_map.as_ref().and_then(|c| c.items.as_ref());
    secret.or(config).map(by_path)
}

/// The mounts of `container` in `pod`, by path, then the image at `/`.
#[must_use]
pub fn mounts_of(pod: &Pod, container: &str) -> Vec<FileMount> {
    let volumes: Vec<&Volume> = pod
        .spec
        .iter()
        .flat_map(|s| s.volumes.iter().flatten())
        .collect();
    let spec = pod
        .spec
        .iter()
        .flat_map(|s| &s.containers)
        .find(|c| c.name == container);
    let mut mounts: Vec<FileMount> = spec
        .iter()
        .flat_map(|c| c.volume_mounts.iter().flatten())
        .filter_map(|m| {
            let path = FilePath::parse(&m.mount_path)?;
            let volume = volumes.iter().find(|v| v.name == m.name).copied();
            let (kind, object, read_only) = classify(volume);
            Some(FileMount {
                path: path.as_str().to_owned(),
                kind,
                volume: Some(m.name.clone()),
                object,
                read_only: read_only || m.read_only == Some(true),
                sub_path: m.sub_path.clone().or_else(|| m.sub_path_expr.clone()),
                items: items_of(volume),
                file: false,
                lost: (kind == FileMountKind::EmptyDir).then_some(FileLost::Replaced),
            })
        })
        .filter(|m| !m.path.is_empty() && m.path != "/")
        .collect();
    mounts.sort_by(|a, b| a.path.cmp(&b.path));
    mounts.push(FileMount {
        path: "/".to_owned(),
        kind: FileMountKind::Image,
        volume: None,
        object: None,
        read_only: spec
            .and_then(|c| c.security_context.as_ref())
            .and_then(|s| s.read_only_root_filesystem)
            == Some(true),
        sub_path: None,
        items: None,
        file: false,
        lost: Some(FileLost::Restart),
    });
    mounts
}

/// The `workingDir` the pod's spec sets for `container`; the image's own is not in the spec.
#[must_use]
pub fn working_dir_of(pod: &Pod, container: &str) -> Option<FilePath> {
    pod.spec
        .iter()
        .flat_map(|s| &s.containers)
        .find(|c| c.name == container)
        .and_then(|c| c.working_dir.as_deref())
        .and_then(FilePath::parse)
}

/// The mount `path` is in: the deepest that holds it.
#[must_use]
pub fn mount_of<'a>(mounts: &'a [FileMount], path: &FilePath) -> Option<&'a FileMount> {
    mounts
        .iter()
        .filter(|m| FilePath::parse(&m.path).is_some_and(|p| path.is_within(&p)))
        .max_by_key(|m| m.path.len())
}

/// Whether `path` is the kernel's: `/proc`, `/sys` or `/dev`.
#[must_use]
pub fn is_kernel(path: &FilePath) -> bool {
    KERNEL
        .iter()
        .filter_map(|k| FilePath::parse(k))
        .any(|k| path.is_within(&k))
}

/// Whether `path` is in a Secret's volume.
#[must_use]
pub fn is_secret(mounts: &[FileMount], path: &FilePath) -> bool {
    match mount_of(mounts, path).map(|m| m.kind) {
        Some(FileMountKind::Secret) => true,
        Some(
            FileMountKind::Claim
            | FileMountKind::ConfigMap
            | FileMountKind::EmptyDir
            | FileMountKind::Image
            | FileMountKind::Other,
        )
        | None => false,
    }
}

/// A refusal with its message key `files.{key}` and the fix that goes with it.
#[must_use]
pub fn refuse(kind: Kind, detail: &str, key: &str, params: &[(&str, &str)]) -> Problem {
    let mut problem = Problem::new(kind, detail);
    let mut summary = Message::new(&format!("files.{key}"));
    let mut fix = Message::new(&format!("files.{key}.fix"));
    for (name, value) in params {
        summary = summary.with(name, *value);
        fix = fix.with(name, *value);
    }
    problem.summary = summary;
    problem.fix_for_occasion(String::new(), fix);
    problem
}

/// A container's mounts and the paths its commands reach, for one request.
#[derive(Debug)]
pub struct Scope {
    /// The container's mounts, by path, the image's last.
    pub mounts: Vec<FileMount>,
    /// The paths a debug container mounts; `None` when commands run in the container itself.
    pub reachable: Option<Vec<String>>,
    /// A mount whose real place the container did not tell ([`Self::locate`]).
    pub unknown: Option<String>,
}

impl Scope {
    /// The real place of each of `paths`, every link followed, and this scope with its mounts where
    /// they really are, by one command. `None` for a path that was not found.
    ///
    /// # Errors
    ///
    /// [`FileError::CommandNotFound`] when the image has no `find` or `readlink`; when the command
    /// fails or its output does not read.
    pub async fn locate<const N: usize>(
        &self,
        target: Target<'_>,
        paths: &[FilePath; N],
    ) -> Result<([Option<FilePath>; N], Self), FileError> {
        let mounted: Vec<FilePath> = self
            .mounts
            .iter()
            .filter(|m| m.kind != FileMountKind::Image)
            .filter_map(|m| FilePath::parse(&m.path))
            .collect();
        let asked: Vec<FilePath> = paths.iter().chain(&mounted).cloned().collect();
        let mut found = real_paths(target, &asked).await?.into_iter();
        let real = paths.each_ref().map(|_| found.next().flatten());
        let places: BTreeMap<FilePath, FilePath> = mounted
            .iter()
            .zip(found)
            .filter_map(|(mount, place)| Some((mount.clone(), place?)))
            .collect();
        // Without `readlink`, `find` prints no real path; `resolve` tells that from missing paths.
        if let [first, ..] = paths.as_slice()
            && places.is_empty()
            && real.iter().all(Option::is_none)
        {
            resolve(target, first).await?;
        }
        let place_of = |path: FilePath| places.get(&path).unwrap_or(&path).as_str().to_owned();
        let reachable: Option<Vec<FilePath>> = self
            .reachable
            .as_ref()
            .map(|paths| paths.iter().filter_map(|p| FilePath::parse(p)).collect());
        // A debug container does not mount every volume.
        let unknown = mounted
            .iter()
            .filter(|mount| reachable.as_ref().is_none_or(|r| r.contains(mount)))
            .find(|mount| !places.contains_key(mount))
            .map(|mount| mount.as_str().to_owned());
        let mounts = self.mounts.iter().cloned().map(|mount| FileMount {
            path: FilePath::parse(&mount.path).map_or(mount.path, place_of),
            ..mount
        });
        let scope = Self {
            mounts: mounts.collect(),
            reachable: reachable.map(|paths| paths.into_iter().map(place_of).collect()),
            unknown,
        };
        Ok((real, scope))
    }

    /// Refuses a deletion or a move while the real place of a mount is unknown: it could empty the
    /// volume.
    ///
    /// # Errors
    ///
    /// A conflict that names the mount.
    pub fn certain(&self) -> Result<(), Box<Problem>> {
        let Some(path) = &self.unknown else {
            return Ok(());
        };
        Err(Box::new(refuse(
            Kind::Conflict,
            &format!(
                "The container does not tell where the volume at {path} really is, so nothing is \
                 deleted or moved."
            ),
            "mountUnknown",
            &[("path", path)],
        )))
    }

    /// Whether the container running the commands has the mount that holds this path.
    #[must_use]
    pub fn reaches(&self, path: &FilePath) -> bool {
        self.reachable.as_ref().is_none_or(|reachable| {
            mount_of(&self.mounts, path).is_some_and(|mount| reachable.contains(&mount.path))
        })
    }

    /// Parses `path` and refuses the kernel's paths and the ones the debug container does not
    /// reach.
    ///
    /// # Errors
    ///
    /// A bad request when it is not an absolute path, a conflict when it is refused.
    pub fn path(&self, path: Option<&str>) -> Result<FilePath, Box<Problem>> {
        let path = path.and_then(FilePath::parse).ok_or_else(|| {
            Box::new(Problem::new(
                Kind::BadRequest,
                "`path` must be an absolute path without `.` or `..` parts.",
            ))
        })?;
        if is_kernel(&path) {
            return Err(kernel());
        }
        if !self.reaches(&path) {
            return Err(Box::new(refuse(
                Kind::Conflict,
                &format!("The debug container can't reach {path}."),
                "imageUnreachable",
                &[("path", path.as_str())],
            )));
        }
        Ok(path)
    }

    /// Refuses a read of a Secret's files, also through a link (`real`).
    ///
    /// # Errors
    ///
    /// A conflict when either path is the kernel's or in a Secret's volume.
    pub fn readable(&self, path: &FilePath, real: &FilePath) -> Result<(), Box<Problem>> {
        if is_kernel(real) {
            return Err(kernel());
        }
        for p in [path, real] {
            if is_secret(&self.mounts, p) {
                let object = mount_of(&self.mounts, p)
                    .and_then(|m| m.object.clone())
                    .unwrap_or_default();
                return Err(Box::new(refuse(
                    Kind::Conflict,
                    "This file is in a Secret's volume; its value is read in the Secret's editor, \
                     after revealing it.",
                    "secret",
                    &[("secret", &object)],
                )));
            }
        }
        Ok(())
    }

    /// Refuses a write where the mount takes none.
    ///
    /// # Errors
    ///
    /// A conflict when the mount is a ConfigMap's, a Secret's or read-only.
    pub fn writable(&self, path: &FilePath) -> Result<(), Box<Problem>> {
        let Some(mount) = mount_of(&self.mounts, path) else {
            return Ok(());
        };
        let editor = match mount.kind {
            FileMountKind::ConfigMap => Some("configMap"),
            FileMountKind::Secret => Some("secret"),
            FileMountKind::Claim
            | FileMountKind::EmptyDir
            | FileMountKind::Image
            | FileMountKind::Other => None,
        };
        if let Some(editor) = editor {
            let object = mount.object.clone().unwrap_or_default();
            return Err(Box::new(refuse(
                Kind::Conflict,
                &format!(
                    "{} is a {editor} volume; its files change in the {editor}'s editor.",
                    mount.path
                ),
                &format!("{editor}ReadOnly"),
                &[("object", &object)],
            )));
        }
        if mount.read_only {
            return Err(Box::new(refuse(
                Kind::Conflict,
                &format!("{} is mounted read-only.", mount.path),
                "readOnly",
                &[("path", &mount.path)],
            )));
        }
        Ok(())
    }

    /// Refuses renaming, moving or deleting `/`, a mount point, or a folder that holds one.
    ///
    /// # Errors
    ///
    /// A conflict for those, and as [`Self::writable`].
    pub fn movable(&self, path: &FilePath) -> Result<(), Box<Problem>> {
        self.whole(path)?;
        self.writable(path)
    }

    /// Refuses taking `/`, a mount point, or a folder that holds one as a whole.
    ///
    /// # Errors
    ///
    /// A conflict for those.
    pub fn whole(&self, path: &FilePath) -> Result<(), Box<Problem>> {
        let holds = self
            .mounts
            .iter()
            .filter_map(|m| FilePath::parse(&m.path))
            .any(|m| m.is_within(path));
        if path.is_root() || holds {
            return Err(Box::new(refuse(
                Kind::Conflict,
                &format!("{path} is or holds a mount point; it stays where the pod mounts it."),
                "mountPoint",
                &[("path", path.as_str())],
            )));
        }
        Ok(())
    }

    /// Refuses downloading a folder as an archive when it is the kernel's, a Secret's, or holds a
    /// mount point. A mounted folder itself is taken.
    ///
    /// # Errors
    ///
    /// A conflict for those.
    pub fn packable(&self, path: &FilePath, real: &FilePath) -> Result<(), Box<Problem>> {
        self.readable(path, real)?;
        let below = self
            .mounts
            .iter()
            .filter_map(|m| FilePath::parse(&m.path))
            .any(|m| m != *real && m.is_within(real));
        if below || real.is_root() {
            self.whole(real)?;
        }
        Ok(())
    }

    /// Whether `a` and `b` are in the same mount, so a move between them is only a rename.
    #[must_use]
    pub fn same_mount(&self, a: &FilePath, b: &FilePath) -> bool {
        let at = |p| mount_of(&self.mounts, p).map(|m| m.path.as_str());
        at(a) == at(b)
    }
}

fn kernel() -> Box<Problem> {
    Box::new(refuse(
        Kind::Conflict,
        "/proc, /sys and /dev are the kernel's, not files; Zeabur does not show them.",
        "kernel",
        &[],
    ))
}

/// Marks the mounts whose mount point is a file, as the container `target` sees it.
///
/// # Errors
///
/// When `stat` fails; a container without it marks nothing.
pub async fn mark_files(target: Target<'_>, mounts: &mut [FileMount]) -> Result<(), FileError> {
    let (at, paths): (Vec<usize>, Vec<FilePath>) = mounts
        .iter()
        .enumerate()
        .filter(|(_, m)| m.kind != FileMountKind::Image)
        .filter_map(|(i, m)| Some((i, FilePath::parse(&m.path)?)))
        .unzip();
    let stats = match stat_all(target, &paths, true).await {
        Err(FileError::CommandNotFound(_)) => return Ok(()),
        stats => stats?,
    };
    for (i, stat) in at.into_iter().zip(stats) {
        if let Some(mount) = mounts.get_mut(i) {
            mount.file = stat.is_some_and(|s| s.kind == EntryKind::File);
        }
    }
    Ok(())
}

/// The kubelet's own entries of a ConfigMap, Secret or projected volume start with this.
const KUBELET_ENTRY: &str = "..";

/// Only regular files outside Secret volumes show a size.
fn shown(entry: Entry, mounts: &[FileMount], path: &FilePath) -> FileEntry {
    let kind = match (entry.kind, entry.target) {
        (EntryKind::Link, None) => FileEntryType::BrokenLink,
        (EntryKind::Directory, _) | (EntryKind::Link, Some(EntryKind::Directory)) => {
            FileEntryType::Directory
        }
        (EntryKind::File, _) | (EntryKind::Link, Some(EntryKind::File)) => FileEntryType::File,
        (EntryKind::Other, _) | (EntryKind::Link, Some(EntryKind::Other | EntryKind::Link)) => {
            FileEntryType::Other
        }
    };
    FileEntry {
        size: (entry.kind == EntryKind::File && !is_secret(mounts, path)).then_some(entry.size),
        link: entry.kind == EntryKind::Link,
        name: entry.name,
        kind,
        modified: entry.modified,
    }
}

/// Whether `path` is one of the kubelet's own entries of the ConfigMap or Secret it is in, or
/// below one: the keys are what the volume holds.
#[must_use]
pub fn is_kubelets(mounts: &[FileMount], path: &FilePath) -> bool {
    mount_of(mounts, path)
        .filter(|m| matches!(m.kind, FileMountKind::ConfigMap | FileMountKind::Secret))
        .and_then(|m| path.as_str().strip_prefix(m.path.as_str()))
        .and_then(|below| below.strip_prefix('/'))
        .is_some_and(|below| below.starts_with(KUBELET_ENTRY))
}

/// What a search below `folder` found, as shown: as [`file_list`] shows a folder's entries. The
/// search itself leaves out what [`is_kubelets`] names.
#[must_use]
pub fn file_matches(folder: &FilePath, found: Found, mounts: &[FileMount]) -> FileMatches {
    let mut items: Vec<FileMatch> = found
        .entries
        .into_iter()
        .filter_map(|(path, entry)| {
            Some(FileMatch {
                folder: path.parent()?.as_str().to_owned(),
                entry: shown(entry, mounts, &path),
            })
        })
        .collect();
    items.sort_by_cached_key(|m| {
        (
            m.entry.kind != FileEntryType::Directory,
            m.entry.name.to_lowercase(),
            m.folder.clone(),
        )
    });
    FileMatches {
        path: folder.as_str().to_owned(),
        items,
        more: found.more,
    }
}

/// A folder's entries as listed.
///
/// In a Secret's volume the sizes are left out. The kubelet's own entries (`..data` and the
/// timestamped folder it points to) in a ConfigMap or Secret mounted at the folder are left out
/// too: the keys are what the volume holds.
#[must_use]
pub fn file_list(folder: &FilePath, listing: Listing, mounts: &[FileMount]) -> FileList {
    let kubelets = mount_of(mounts, folder).is_some_and(|m| {
        matches!(m.kind, FileMountKind::ConfigMap | FileMountKind::Secret)
            && m.path == folder.as_str()
    });
    let hidden = |name: &str| kubelets && name.starts_with(KUBELET_ENTRY);
    let dropped = listing.entries.iter().filter(|e| hidden(&e.name)).count();
    let items = listing
        .entries
        .into_iter()
        .filter(|e| !hidden(&e.name))
        .filter_map(|entry| {
            let path = folder.join(&entry.name)?;
            Some(shown(entry, mounts, &path))
        })
        .collect();
    FileList {
        path: folder.as_str().to_owned(),
        items,
        total_size: listing.total.saturating_sub(dropped),
        more: listing.more,
    }
}

fn is_text(bytes: &[u8]) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes.to_vec()).ok()
}

/// The preview of the file `real` from what reading up to [`MAX_PREVIEW`] bytes of it answered;
/// `text` is absent when it is not UTF-8 text.
///
/// # Errors
///
/// The read's error, unless the file is larger than [`MAX_PREVIEW`].
pub fn file_preview(
    real: &FilePath,
    answer: Result<Vec<u8>, FileError>,
) -> Result<FilePreview, FileError> {
    match answer {
        Ok(bytes) => Ok(FilePreview {
            path: real.as_str().to_owned(),
            size: bytes.len() as u64,
            text: is_text(&bytes),
            too_large: false,
        }),
        Err(FileError::TooLarge { size, .. }) => Ok(FilePreview {
            path: real.as_str().to_owned(),
            size,
            text: None,
            too_large: true,
        }),
        Err(e) => Err(e),
    }
}

/// The limits of this server.
pub const LIMITS: FileLimits = FileLimits {
    entries: MAX_ENTRIES,
    transfer: MAX_TRANSFER,
    preview: MAX_PREVIEW,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::{FileMountKind, FilePath, Pod, is_kernel, is_secret, mounts_of};

    fn pod() -> Pod {
        serde_json::from_value(json!({
            "metadata": {"name": "web-1"},
            "spec": {
                "containers": [{"name": "web", "volumeMounts": [
                    {"name": "data", "mountPath": "/data"},
                    {"name": "config", "mountPath": "/config"},
                    {"name": "db", "mountPath": "/run/secrets/db"},
                    {"name": "tls", "mountPath": "/tls"},
                    {"name": "token", "mountPath": "/var/run/secrets/kubernetes.io/serviceaccount", "readOnly": true},
                    {"name": "scratch", "mountPath": "/tmp"},
                    {"name": "data", "mountPath": "/logs", "subPath": "logs", "readOnly": true},
                    {"name": "store", "mountPath": "/mnt/secrets-store"}
                ]}],
                "volumes": [
                    {"name": "data", "persistentVolumeClaim": {"claimName": "uploads"}},
                    {"name": "config", "configMap": {"name": "web-config"}},
                    {"name": "db", "secret": {"secretName": "db-credentials"}},
                    {"name": "tls", "projected": {"sources": [{"podCertificate": {
                        "signerName": "example.com/web", "keyType": "ED25519", "credentialBundlePath": "tls.pem"
                    }}]}},
                    {"name": "token", "projected": {"sources": [{"serviceAccountToken": {"path": "token"}}]}},
                    {"name": "scratch", "emptyDir": {}},
                    {"name": "store", "csi": {"driver": "secrets-store.csi.k8s.io"}}
                ]
            }
        }))
        .unwrap()
    }

    fn path(p: &str) -> FilePath {
        FilePath::parse(p).unwrap()
    }

    #[test]
    fn a_renamed_key_is_found_by_the_path_of_its_file() {
        let pod: Pod = serde_json::from_value(json!({
            "spec": {
                "containers": [{"name": "web", "volumeMounts": [
                    {"name": "all", "mountPath": "/all"},
                    {"name": "picked", "mountPath": "/picked"},
                    {"name": "mixed", "mountPath": "/mixed"},
                    {"name": "same-name", "mountPath": "/same-name"},
                    {"name": "one-source", "mountPath": "/one-source"}
                ]}],
                "volumes": [
                    {"name": "all", "configMap": {"name": "web-config"}},
                    {"name": "picked", "configMap": {"name": "web-config", "items": [
                        {"key": "actual", "path": "config.yaml"}
                    ]}},
                    {"name": "mixed", "projected": {"sources": [
                        {"configMap": {"name": "web-config"}},
                        {"configMap": {"name": "shared-config"}}
                    ]}},
                    {"name": "same-name", "projected": {"sources": [
                        {"configMap": {"name": "app", "items": [
                            {"key": "settings", "path": "config.json"}
                        ]}},
                        {"secret": {"name": "app", "items": [
                            {"key": "token", "path": "token.txt"}
                        ]}}
                    ]}},
                    {"name": "one-source", "projected": {"sources": [
                        {"secret": {"name": "app", "items": [
                            {"key": "token", "path": "token.txt"}
                        ]}}
                    ]}}
                ]
            }
        }))
        .unwrap();
        let mounts = mounts_of(&pod, "web");
        let items = |p: &str| mounts.iter().find(|m| m.path == p).unwrap().items.clone();
        assert_eq!(items("/all"), None);
        assert_eq!(
            items("/picked"),
            Some(BTreeMap::from([(
                "config.yaml".to_owned(),
                "actual".to_owned()
            )]))
        );
        assert_eq!(items("/mixed"), Some(BTreeMap::new()));
        assert_eq!(items("/same-name"), Some(BTreeMap::new()));
        assert_eq!(
            items("/one-source"),
            Some(BTreeMap::from([(
                "token.txt".to_owned(),
                "token".to_owned()
            )]))
        );
    }

    #[test]
    fn mounts_say_what_holds_credentials_and_what_takes_writes() {
        let mounts = mounts_of(&pod(), "web");
        let kind = |p: &str| {
            let m = mounts.iter().find(|m| m.path == p).unwrap();
            (m.kind, m.read_only, m.object.clone())
        };
        assert_eq!(
            kind("/data"),
            (FileMountKind::Claim, false, Some("uploads".to_owned()))
        );
        assert_eq!(
            kind("/config"),
            (
                FileMountKind::ConfigMap,
                true,
                Some("web-config".to_owned())
            )
        );
        assert_eq!(
            kind("/run/secrets/db"),
            (
                FileMountKind::Secret,
                true,
                Some("db-credentials".to_owned())
            )
        );
        assert_eq!(
            kind("/var/run/secrets/kubernetes.io/serviceaccount").0,
            FileMountKind::Secret
        );
        assert!(is_secret(&mounts, &path("/tls/tls.pem")));
        assert_eq!(kind("/mnt/secrets-store").0, FileMountKind::Secret);
        assert_eq!(kind("/tmp"), (FileMountKind::EmptyDir, false, None));
        assert_eq!(
            kind("/logs"),
            (FileMountKind::Claim, true, Some("uploads".to_owned()))
        );
        let logs = mounts.iter().find(|m| m.path == "/logs").unwrap();
        assert_eq!(logs.sub_path.as_deref(), Some("logs"));
        assert_eq!(mounts.last().map(|m| m.kind), Some(FileMountKind::Image));
        assert!(is_secret(&mounts, &path("/run/secrets/db/..data/password")));
        assert!(is_secret(&mounts, &path("/run/secrets/db")));
        assert!(!is_secret(&mounts, &path("/run/secrets")));
        assert!(!is_secret(&mounts, &path("/data/secret")));
        assert!(is_kernel(&path("/proc/1/environ")));
        assert!(!is_kernel(&path("/process")));
    }
}
