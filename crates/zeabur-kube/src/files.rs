//! A container's files, read and written through `pods/exec` as the person.
//!
//! As `kubectl cp` does, `tar` packs a file on the way out and unpacks one on the way in
//! [kubectl-cp]. A folder is listed with `find` and `stat`, which GNU coreutils, findutils and
//! BusyBox all have.
//!
//! # No shell
//!
//! Names come from people and from the container itself, so none is ever put into a command
//! line that a shell parses. Every command is an argument vector that kube-apiserver passes to
//! the container runtime as it is (`command=` once per argument [k8s-exec]); a path is always
//! absolute, so it never starts with `-`, and an archive member is written `./name`. Names may
//! hold spaces, newlines, quotes or any other byte but `/` and NUL:
//!
//! - `find -print0` ends each name with NUL, the one byte a name cannot hold.
//! - `stat` prints its numbers before the path it was given, and the path is checked against the
//!   one asked for, so a name with a line break cannot pass for another entry.
//! - A file goes into the container inside a tar archive Zeabur writes itself, on standard input.
//!
//! [kubectl-cp]: https://kubernetes.io/docs/reference/kubectl/generated/kubectl_cp/
//! [k8s-exec]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/#connect-get-exec-pod-v1-core

pub mod browse;

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{Stream, StreamExt as _};
use tar::{EntryType, Header};
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, BufReader,
};

use crate::port::{
    Cluster, ClusterError, ExecStream, ExitStatus, MAX_ERROR, read_error, write_until_exit,
};

/// The longest path accepted, as Linux's `PATH_MAX`.
const MAX_PATH: usize = 4096;
/// The longest name accepted, as Linux's `NAME_MAX`.
const MAX_NAME: usize = 255;
/// The most of a folder's names read before it counts as larger than can be listed.
const MAX_NAMES_OUTPUT: usize = 16 * 1024 * 1024;
/// The most URL bytes for the path arguments of one `stat`.
const STAT_BATCH_BYTES: usize = 24 * 1024;
/// The most paths one `stat` is given.
const STAT_BATCH: usize = 200;
/// The `stat` calls of one listing at once.
const STAT_CONCURRENCY: usize = 4;
const BLOCK: usize = 512;
/// The most of a search's paths read.
const MAX_SEARCH_OUTPUT: usize = 1024 * 1024;
/// How long a search runs before it answers with what it has found.
const SEARCH_TIME: Duration = Duration::from_secs(10);
/// How long Zeabur waits for the bytes of a move or a copy.
const COPY_TIME: Duration = Duration::from_hours(1);
/// The most of a folder's file sizes read before it counts as too large.
const MAX_SIZES_OUTPUT: usize = 1024 * 1024;

/// An absolute path in a container: no `.` or `..` component, no NUL, no empty component, no
/// trailing `/` but for the root itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FilePath(String);

impl FilePath {
    /// The root, `/`.
    #[must_use]
    pub fn root() -> Self {
        Self("/".to_owned())
    }

    /// `path`, when it is one (see [`FilePath`]); a trailing `/` and repeated `/` are dropped.
    #[must_use]
    pub fn parse(path: &str) -> Option<Self> {
        if !path.starts_with('/') || path.len() > MAX_PATH || path.contains('\0') {
            return None;
        }
        let mut parts = Vec::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if !valid_name(part) {
                return None;
            }
            parts.push(part);
        }
        Some(Self(format!("/{}", parts.join("/"))))
    }

    /// The path as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is `/`.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0 == "/"
    }

    /// The folder it is in; `None` for `/`.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        let cut = self.0.rfind('/')?;
        if self.is_root() {
            return None;
        }
        Some(Self(
            self.0
                .get(..cut)
                .filter(|p| !p.is_empty())
                .unwrap_or("/")
                .to_owned(),
        ))
    }

    /// Its last component; `None` for `/`.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        let cut = self.0.rfind('/')?;
        self.0.get(cut + 1..).filter(|n| !n.is_empty())
    }

    /// `name` inside this folder, when `name` is one ([`valid_name`]).
    #[must_use]
    pub fn join(&self, name: &str) -> Option<Self> {
        if !valid_name(name) {
            return None;
        }
        let joined = if self.is_root() {
            format!("/{name}")
        } else {
            format!("{}/{name}", self.0)
        };
        (joined.len() <= MAX_PATH).then_some(Self(joined))
    }

    /// Whether this is `folder` or inside it.
    #[must_use]
    pub fn is_within(&self, folder: &Self) -> bool {
        folder.is_root()
            || self.0 == folder.0
            || self
                .0
                .strip_prefix(folder.0.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

impl std::fmt::Display for FilePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `name` can be one entry of a folder: not empty, not `.` or `..`, no `/` or NUL, at
/// most 255 bytes. Anything else goes, a leading `-`, spaces and line breaks included.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= MAX_NAME
        && !name.contains(['/', '\0'])
}

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A folder.
    Directory,
    /// A symbolic link.
    Link,
    /// A device, socket or pipe.
    Other,
}

impl EntryKind {
    /// From `st_mode`'s file type bits [inode].
    ///
    /// [inode]: https://man7.org/linux/man-pages/man7/inode.7.html
    #[must_use]
    pub const fn from_mode(mode: u32) -> Self {
        match mode & 0o170_000 {
            0o100_000 => Self::File,
            0o040_000 => Self::Directory,
            0o120_000 => Self::Link,
            _ => Self::Other,
        }
    }
}

/// What `stat` says of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    /// What it is.
    pub kind: EntryKind,
    /// Its size in bytes.
    pub size: u64,
    /// When it was last modified, in seconds since 1970.
    pub modified: i64,
}

/// The owner, group and permission bits of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rights {
    /// The user id of its owner.
    pub owner: u32,
    /// The id of its group.
    pub group: u32,
    /// Its permission bits, with the special ones.
    pub mode: u32,
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: EntryKind,
    /// For a link, what it points to; `None` when that does not exist.
    pub target: Option<EntryKind>,
    /// Its size, or for a link its target's.
    pub size: u64,
    /// When it was last modified.
    pub modified: i64,
}

/// A folder's entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The first entries by name, at most the limit asked for.
    pub entries: Vec<Entry>,
    /// How many entries the folder has (that match the filter).
    pub total: usize,
    /// The folder has more names than Zeabur reads; `total` counts those read.
    pub more: bool,
}

/// Why a command failed, from what it wrote to standard error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// No such file or folder.
    NotFound,
    /// The container's user may not.
    PermissionDenied,
    /// The file system is mounted read-only.
    ReadOnly,
    /// Something of that name is already there.
    Exists,
    /// A path that should be a folder is not.
    NotADirectory,
    /// A path that should be a file is a folder.
    IsADirectory,
    /// The volume is full.
    NoSpace,
    /// Anything else.
    Other,
}

impl Failure {
    /// The failure the messages of coreutils, findutils, BusyBox and the C library name.
    #[must_use]
    pub fn of(message: &str) -> Self {
        let has = |text: &str| message.contains(text);
        if has("No such file") {
            Self::NotFound
        } else if has("Permission denied") || has("Operation not permitted") {
            Self::PermissionDenied
        } else if has("Read-only file system") {
            Self::ReadOnly
        } else if has("File exists") {
            Self::Exists
        } else if has("Not a directory") {
            Self::NotADirectory
        } else if has("Is a directory") {
            Self::IsADirectory
        } else if has("No space left") || has("Disk quota exceeded") {
            Self::NoSpace
        } else {
            Self::Other
        }
    }
}

/// Why a file operation failed.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// kube-apiserver refused or could not open the stream.
    #[error(transparent)]
    Cluster(#[from] ClusterError),
    /// The image does not have the command (a distroless image has no `tar`).
    #[error("the container has no {0}")]
    CommandNotFound(String),
    /// The command failed; `message` is what it wrote to standard error.
    #[error("{message}")]
    Failed {
        /// Why, as far as the message tells.
        failure: Failure,
        /// Standard error, or the runtime's message.
        message: String,
    },
    /// A file was asked for, and the path is something else.
    #[error("not a file")]
    NotAFile(EntryKind),
    /// The file is larger than the limit.
    #[error("{size} bytes is more than {limit}")]
    TooLarge {
        /// Its size.
        size: u64,
        /// The limit.
        limit: u64,
    },
    /// The command still runs after the time Zeabur waits for it.
    #[error("still running after {} seconds", .0.as_secs())]
    TooLong(Duration),
    /// The source of a move changed while it was copied.
    #[error("changed while it was copied")]
    Changed,
    /// A replacement did not end, and `at` may hold files that belong elsewhere.
    #[error("{error}")]
    Left {
        /// Why it did not end.
        error: Box<Self>,
        /// Where to look for them.
        at: Vec<FilePath>,
    },
    /// The stream did not carry what the command writes.
    #[error("unexpected output: {0}")]
    Protocol(String),
}

impl FileError {
    fn failed(message: String) -> Self {
        Self::Failed {
            failure: Failure::of(&message),
            message,
        }
    }
}

/// The container a command runs in.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    /// The person's cluster.
    pub cluster: &'a dyn Cluster,
    /// The pod's namespace.
    pub namespace: &'a str,
    /// The pod.
    pub pod: &'a str,
    /// The container.
    pub container: &'a str,
}

impl std::fmt::Debug for Target<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("namespace", &self.namespace)
            .field("pod", &self.pod)
            .field("container", &self.container)
            .finish_non_exhaustive()
    }
}

// ── Commands ─────────────────────────────────────────────────────────────────────────────────

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_owned()).collect()
}

/// Whether the image has `tar`: any answer but "not found" says so.
#[must_use]
pub fn probe_command() -> Vec<String> {
    argv(&["tar", "--help"])
}

/// The names in `folder`, each ended by NUL. `folder/.` makes `find` follow a folder that is a
/// link (`/var/run` → `/run`).
#[must_use]
pub fn names_command(folder: &FilePath) -> Vec<String> {
    argv(&[
        "find",
        &dot(folder),
        "-mindepth",
        "1",
        "-maxdepth",
        "1",
        "-print0",
    ])
}

/// The paths below `folder` whose name contains `text`, ignoring case, each ended by NUL. The
/// kernel's folders are not entered, and neither is a folder behind a link.
#[must_use]
pub fn search_command(folder: &FilePath, text: &str) -> Vec<String> {
    let mut command = argv(&["find", &dot(folder), "-mindepth", "1"]);
    if folder.is_root() {
        command.extend(argv(&[
            "(", "-path", "/./proc", "-o", "-path", "/./sys", "-o", "-path", "/./dev", ")",
            "-prune", "-o",
        ]));
    }
    command.extend(argv(&["-iname", &pattern_of(text), "-print0"]));
    command
}

/// The `find -iname` pattern of a name that contains `text`.
fn pattern_of(text: &str) -> String {
    let mut pattern = "*".to_owned();
    for c in text.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('*');
    pattern
}

/// The size of `path`, or of each file below it, one line each.
#[must_use]
pub fn sizes_command(path: &FilePath) -> Vec<String> {
    argv(&[
        "find",
        path.as_str(),
        "-type",
        "f",
        "-exec",
        "stat",
        "-c",
        "%s",
        "--",
        "{}",
        "+",
    ])
}

fn dot(folder: &FilePath) -> String {
    if folder.is_root() {
        "/.".to_owned()
    } else {
        format!("{folder}/.")
    }
}

/// The type bits, size and time of each path, one line each, the path last. `follow` reads what
/// a link points to instead of the link.
#[must_use]
pub fn stat_command(paths: &[FilePath], follow: bool) -> Vec<String> {
    let mut command = argv(&["stat"]);
    if follow {
        command.push("-L".to_owned());
    }
    command.extend(argv(&["-c", "%f %s %Y %n", "--"]));
    command.extend(paths.iter().map(|p| p.as_str().to_owned()));
    command
}

/// The path with every link resolved.
#[must_use]
pub fn resolve_command(path: &FilePath) -> Vec<String> {
    argv(&["readlink", "-f", "--", path.as_str()])
}

/// Each of `paths` that exists, up to a NUL, then the path with every link resolved, on a line.
#[must_use]
pub fn real_paths_command(paths: &[FilePath]) -> Vec<String> {
    let mut command = argv(&["find"]);
    command.extend(paths.iter().map(|p| p.as_str().to_owned()));
    command.extend(argv(&[
        "-maxdepth",
        "0",
        "-print0",
        "-exec",
        "readlink",
        "-f",
        "--",
        "{}",
        ";",
    ]));
    command
}

/// The folder a command starts in, links resolved: the program's own, from the image or the
/// container's `workingDir`.
#[must_use]
pub fn working_dir_command() -> Vec<String> {
    argv(&["readlink", "-f", "--", "."])
}

/// The owner, group and permission bits of `path`.
#[must_use]
pub fn rights_command(path: &FilePath) -> Vec<String> {
    argv(&["stat", "-c", "%u:%g %a", "--", path.as_str()])
}

/// A tar archive of `path` alone on standard output, as `kubectl cp` reads a file
/// (`tar cf - …`); links are archived as links, not followed.
#[must_use]
pub fn pack_command(path: &FilePath) -> Option<Vec<String>> {
    let parent = path.parent()?;
    let name = path.name()?;
    Some(argv(&[
        "tar",
        "-c",
        "-f",
        "-",
        "-C",
        parent.as_str(),
        &format!("./{name}"),
    ]))
}

/// Unpacks the archive on standard input into `folder`, as `kubectl cp` writes (`tar -xmf -`),
/// owned by the container's user rather than the archive's (`-o`).
#[must_use]
pub fn unpack_command(folder: &FilePath) -> Vec<String> {
    argv(&["tar", "-x", "-m", "-o", "-f", "-", "-C", folder.as_str()])
}

/// Makes the folder `path`.
#[must_use]
pub fn make_dir_command(path: &FilePath) -> Vec<String> {
    argv(&["mkdir", "--", path.as_str()])
}

/// Makes the folder `path` that only the container's user can open.
fn make_private_dir_command(path: &FilePath) -> Vec<String> {
    argv(&["mkdir", "-m", "700", "--", path.as_str()])
}

/// Renames `from` to `to`, and leaves what is at `to`.
#[must_use]
pub fn rename_command(from: &FilePath, to: &FilePath) -> Vec<String> {
    argv(&["mv", "-n", "--", from.as_str(), to.as_str()])
}

/// Puts `from` into `folder` under its own name, and leaves what has that name there. The slash
/// at the end keeps `mv` from making a file in the place of a folder that is gone.
fn move_into_command(from: &FilePath, folder: &FilePath) -> Vec<String> {
    let into = format!("{}/", folder.as_str().trim_end_matches('/'));
    argv(&["mv", "-n", "--", from.as_str(), &into])
}

/// Prints the inode, size and time of change of `path` and everything in it.
fn versions_command(path: &FilePath) -> Vec<String> {
    let versions = ["-exec", "stat", "-c", "%i %s %y", "--", "{}", "+"];
    argv(&[&["find", path.as_str()], versions.as_slice()].concat())
}

/// Copies `from`, and everything in it when it is a folder, to `to`. Times, owners and permission
/// bits are kept as far as the container's user may, and links are copied as links.
#[must_use]
pub fn copy_command(from: &FilePath, to: &FilePath) -> Vec<String> {
    argv(&["cp", "-a", "--", from.as_str(), to.as_str()])
}

/// Gives `path` to `owner` (`uid:gid`).
#[must_use]
pub fn owner_command(path: &FilePath, owner: &str) -> Vec<String> {
    argv(&["chown", owner, "--", path.as_str()])
}

/// Sets the permission bits of `path`, in octal.
#[must_use]
pub fn mode_command(path: &FilePath, mode: &str) -> Vec<String> {
    argv(&["chmod", mode, "--", path.as_str()])
}

/// Puts the file `from` in the place of the file `to`, in one step within a file system.
#[must_use]
pub fn swap_command(from: &FilePath, to: &FilePath) -> Vec<String> {
    argv(&["mv", "-f", "--", from.as_str(), to.as_str()])
}

/// Deletes `path`, and everything in it when it is a folder.
#[must_use]
pub fn remove_command(path: &FilePath) -> Vec<String> {
    argv(&["rm", "-r", "-f", "--", path.as_str()])
}

// ── Parsing ──────────────────────────────────────────────────────────────────────────────────

/// What `find -print0` printed below `folder`, without the folder itself.
fn parse_below(output: &[u8], folder: &FilePath) -> Vec<String> {
    let prefix = format!("{}/", dot(folder));
    output
        .split(|b| *b == 0)
        .filter_map(|item| {
            String::from_utf8_lossy(item)
                .strip_prefix(prefix.as_str())
                .map(str::to_owned)
        })
        .collect()
}

/// The names `find -print0` printed for `folder` ([`names_command`]); anything not under it is
/// left out.
#[must_use]
pub fn parse_names(output: &[u8], folder: &FilePath) -> Vec<String> {
    let mut names = parse_below(output, folder);
    names.retain(|name| valid_name(name));
    names
}

/// The paths `find -print0` printed for `folder` ([`search_command`]). The part after the last NUL
/// is left out: a read that stopped may have cut it.
#[must_use]
pub fn parse_found(output: &[u8], folder: &FilePath) -> Vec<FilePath> {
    let whole = output.iter().rposition(|b| *b == 0).unwrap_or(0);
    parse_below(output.get(..whole).unwrap_or_default(), folder)
        .iter()
        .filter_map(|below| FilePath::parse(&format!("{folder}/{below}")))
        .collect()
}

/// What `stat` printed for `paths` ([`stat_command`]), in their order.
///
/// `None` for a path it printed nothing for (gone since it was listed). Each line must end with
/// the path asked for,
/// so a line break inside a name cannot shift the others.
#[must_use]
pub fn parse_stats(output: &[u8], paths: &[FilePath]) -> Vec<Option<Stat>> {
    let mut rest = output;
    paths
        .iter()
        .map(|path| {
            let parsed = parse_stat_line(rest, path.as_str().as_bytes());
            if let Some((stat, after)) = parsed {
                rest = after;
                Some(stat)
            } else {
                None
            }
        })
        .collect()
}

fn parse_stat_line<'a>(input: &'a [u8], path: &[u8]) -> Option<(Stat, &'a [u8])> {
    let (mode, input) = token(input)?;
    let (size, input) = token(input)?;
    let (modified, input) = token(input)?;
    let input = input.strip_prefix(path)?.strip_prefix(b"\n")?;
    Some((
        Stat {
            kind: EntryKind::from_mode(u32::from_str_radix(mode, 16).ok()?),
            size: size.parse().ok()?,
            modified: modified.parse().ok()?,
        },
        input,
    ))
}

/// Reads what [`real_paths_command`] printed for `paths`: the real path of each, `None` for one it
/// printed none for.
///
/// A path can hold a line break. So what is before each NUL must end with one of `paths`, in their
/// order, and only one may fit; `None` for any other output.
#[must_use]
pub fn parse_real_paths(output: &[u8], paths: &[FilePath]) -> Option<Vec<Option<FilePath>>> {
    let mut parts = std::str::from_utf8(output).ok()?.split('\0');
    let last = parts.next_back()?;
    let mut real = vec![None; paths.len()];
    // The path the next line belongs to.
    let mut printed = None;
    for part in parts {
        let next = printed.map_or(0, |at: usize| at + 1);
        let mut fits = paths
            .iter()
            .enumerate()
            .skip(next)
            .filter_map(|(at, path)| {
                let line = part.strip_suffix(path.as_str())?;
                (line.is_empty() || line.ends_with('\n')).then_some((at, line))
            });
        let (at, line) = fits.next()?;
        if fits.any(|(_, other)| other != line) {
            return None;
        }
        keep_line(&mut real, printed, line)?;
        printed = Some(at);
    }
    keep_line(&mut real, printed, last)?;
    Some(real)
}

/// Keeps `line`, empty or a path and a line break, as the real path of `printed`; `None` when it is
/// neither.
fn keep_line(real: &mut [Option<FilePath>], printed: Option<usize>, line: &str) -> Option<()> {
    if !line.is_empty() {
        let path = FilePath::parse(line.strip_suffix('\n')?)?;
        *real.get_mut(printed?)? = Some(path);
    }
    Some(())
}

fn token(input: &[u8]) -> Option<(&str, &[u8])> {
    let end = input.iter().position(|b| *b == b' ')?;
    let (word, rest) = input.split_at(end);
    let word = std::str::from_utf8(word).ok()?;
    let valid = !word.is_empty() && word.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    valid.then_some((word, rest.get(1..)?))
}

/// Folders first, then by name without regard to case.
fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

// ── Tar ──────────────────────────────────────────────────────────────────────────────────────

/// One GNU header block: the ustar layout [ustar] with the GNU magic, which GNU tar and BusyBox
/// both read [gnu-tar]. A name longer than 99 bytes is cut here; [`entry_header`] puts the whole
/// name in a GNU long name entry (`L`) before it.
///
/// [ustar]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/pax.html#tag_20_94_13_06
/// [gnu-tar]: https://www.gnu.org/software/tar/manual/html_node/Standard.html
fn header(name: &[u8], size: u64, kind: EntryType, modified: u64, mode: u32) -> Header {
    let mut header = Header::new_gnu();
    let short = name.get(..99).unwrap_or(name);
    if let Some(field) = header.as_old_mut().name.get_mut(..short.len()) {
        field.copy_from_slice(short);
    }
    header.set_mode(mode);
    header.set_uid(0);
    header.set_gid(0);
    header.set_size(size);
    header.set_mtime(modified);
    header.set_entry_type(kind);
    header.set_cksum();
    header
}

fn padding(size: u64) -> usize {
    let rest = usize::try_from(size % BLOCK as u64).unwrap_or(0);
    if rest == 0 { 0 } else { BLOCK - rest }
}

/// The headers that come before a file of `name` and `size` in an archive.
#[must_use]
pub(crate) fn file_header(name: &str, size: u64, modified: u64, mode: u32) -> Vec<u8> {
    entry_header(name, EntryType::Regular, size, modified, mode)
}

/// The headers that come before an entry of `name`, `kind` and `size` in an archive.
pub(crate) fn entry_header(
    name: &str,
    kind: EntryType,
    size: u64,
    modified: u64,
    mode: u32,
) -> Vec<u8> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(3 * BLOCK);
    if bytes.len() > 99 {
        let long = u64::try_from(bytes.len() + 1).unwrap_or(u64::MAX);
        out.extend_from_slice(
            header(b"././@LongLink", long, EntryType::GNULongName, 0, 0o644).as_bytes(),
        );
        out.extend_from_slice(bytes);
        out.push(0);
        out.resize(out.len() + padding(long), 0);
    }
    out.extend_from_slice(header(bytes, size, kind, modified, mode).as_bytes());
    out
}

/// What follows a file of `size` bytes to the end of the archive: its padding, then two empty
/// blocks.
#[must_use]
pub fn archive_end(size: u64) -> Vec<u8> {
    vec![0; padding(size) + 2 * BLOCK]
}

/// The type and size of a header block's entry, after its checksum is checked.
fn parse_header(block: &[u8; BLOCK]) -> Result<(u8, u64), FileError> {
    if block.iter().all(|b| *b == 0) {
        return Err(FileError::Protocol("the archive is empty".to_owned()));
    }
    let header = Header::from_byte_slice(block);
    let mut summed = header.clone();
    summed.set_cksum();
    if header.cksum().ok() != summed.cksum().ok() {
        return Err(FileError::Protocol(
            "a header with a wrong checksum".to_owned(),
        ));
    }
    let size = header
        .entry_size()
        .map_err(|e| FileError::Protocol(format!("a size that is not a number ({e})")))?;
    Ok((header.entry_type().as_byte(), size))
}

fn pax_size(records: &[u8]) -> Option<u64> {
    String::from_utf8_lossy(records).lines().find_map(|line| {
        let (_, record) = line.split_once(' ')?;
        record.strip_prefix("size=")?.parse().ok()
    })
}

async fn read_block(
    input: &mut (impl AsyncRead + Unpin + ?Sized),
) -> Result<[u8; BLOCK], FileError> {
    let mut block = [0_u8; BLOCK];
    input
        .read_exact(&mut block)
        .await
        .map_err(|e| FileError::Protocol(format!("the archive ended early ({e})")))?;
    Ok(block)
}

/// Reads the headers of the archive's first entry, skipping pax and GNU long name entries; its
/// type flag and size.
async fn first_entry(
    input: &mut (impl AsyncRead + Unpin + ?Sized),
) -> Result<(u8, u64), FileError> {
    let mut size_override = None;
    loop {
        let block = read_block(input).await?;
        let (kind, size) = parse_header(&block)?;
        match kind {
            b'x' | b'g' | b'L' | b'K' => {
                let length = usize::try_from(size)
                    .ok()
                    .filter(|s| *s <= 1024 * 1024)
                    .ok_or_else(|| FileError::Protocol("a header too long".to_owned()))?;
                let mut data = vec![0_u8; length + padding(size)];
                input
                    .read_exact(&mut data)
                    .await
                    .map_err(|e| FileError::Protocol(format!("the archive ended early ({e})")))?;
                if kind == b'x' {
                    size_override = pax_size(data.get(..length).unwrap_or_default());
                }
            }
            _ => return Ok((kind, size_override.unwrap_or(size))),
        }
    }
}

const fn entry_kind(flag: u8) -> EntryKind {
    match flag {
        b'0' | 0 | b'7' => EntryKind::File,
        b'5' => EntryKind::Directory,
        b'2' | b'1' => EntryKind::Link,
        _ => EntryKind::Other,
    }
}

// ── Running ──────────────────────────────────────────────────────────────────────────────────

struct Output {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: String,
    /// Standard output was longer than asked for; the process was left.
    cut: bool,
}

/// Standard output was longer than asked for.
struct Cut;

/// Reads standard output into `out` and returns what is kept of standard error. Once the output is
/// cut, nobody reads the rest of it, so the end of standard error may never come.
async fn read_both(
    out: &mut Vec<u8>,
    output: impl AsyncRead + Unpin,
    error: impl AsyncRead + Unpin,
    cap: usize,
) -> Result<Vec<u8>, Cut> {
    let ((), stderr) = tokio::try_join!(read_into(out, output, cap), async {
        Ok(read_error(error).await)
    })?;
    Ok(stderr)
}

/// Reads up to `cap` bytes into `out`.
async fn read_into(
    out: &mut Vec<u8>,
    mut reader: impl AsyncRead + Unpin,
    cap: usize,
) -> Result<(), Cut> {
    let mut buffer = vec![0_u8; 16 * 1024];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => {
                out.extend_from_slice(buffer.get(..n).unwrap_or_default());
                if out.len() > cap {
                    out.truncate(cap);
                    return Err(Cut);
                }
            }
        }
    }
}

fn error_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

async fn open(target: Target<'_>, command: &[String]) -> Result<ExecStream, FileError> {
    Ok(target
        .cluster
        .stream(target.namespace, target.pod, target.container, command)
        .await?)
}

fn not_found(command: &[String]) -> FileError {
    FileError::CommandNotFound(command.first().cloned().unwrap_or_default())
}

async fn run(target: Target<'_>, command: &[String], cap: usize) -> Result<Output, FileError> {
    let ExecStream {
        input,
        output,
        error,
        exit,
    } = open(target, command).await?;
    drop(input);
    let mut stdout = Vec::new();
    let Ok(stderr) = read_both(&mut stdout, output, error, cap).await else {
        return Ok(Output {
            status: ExitStatus::Exited(0),
            stdout,
            stderr: String::new(),
            cut: true,
        });
    };
    let status = exit.await;
    if status == ExitStatus::CommandNotFound {
        return Err(not_found(command));
    }
    Ok(Output {
        status,
        stdout,
        stderr: error_text(&stderr),
        cut: false,
    })
}

/// [`run`], failing unless the command exits with `0`.
async fn succeed(target: Target<'_>, command: &[String], cap: usize) -> Result<Vec<u8>, FileError> {
    let output = run(target, command, cap).await?;
    match output.status {
        ExitStatus::Exited(0) => Ok(output.stdout),
        ExitStatus::Exited(_) => Err(FileError::failed(output.stderr)),
        ExitStatus::Failed(message) => Err(FileError::failed(if output.stderr.is_empty() {
            message
        } else {
            output.stderr
        })),
        ExitStatus::CommandNotFound => Err(not_found(command)),
    }
}

/// Whether the container has `tar`; [`FileError::CommandNotFound`] when it has not.
///
/// # Errors
///
/// When it has not, or the stream cannot be opened.
pub async fn probe(target: Target<'_>) -> Result<(), FileError> {
    run(target, &probe_command(), 0).await.map(drop)
}

/// The entries of `folder` whose name contains `filter` (ignoring case): the first `limit` by
/// name, sorted folders first, and how many there are.
///
/// # Errors
///
/// When a command is missing or fails (the folder does not exist, or the container's user may
/// not read it).
pub async fn list(
    target: Target<'_>,
    folder: &FilePath,
    filter: Option<&str>,
    limit: usize,
) -> Result<Listing, FileError> {
    let output = run(target, &names_command(folder), MAX_NAMES_OUTPUT).await?;
    if !output.cut && output.status != ExitStatus::Exited(0) && output.stdout.is_empty() {
        return Err(FileError::failed(match output.status {
            ExitStatus::Failed(message) if output.stderr.is_empty() => message,
            ExitStatus::Exited(_) | ExitStatus::CommandNotFound | ExitStatus::Failed(_) => {
                output.stderr
            }
        }));
    }
    let mut names = parse_names(&output.stdout, folder);
    if let Some(filter) = filter.map(str::to_lowercase).filter(|f| !f.is_empty()) {
        names.retain(|name| name.to_lowercase().contains(&filter));
    }
    // The order of `by_name`, with each name made lower case once: a folder can hold very many.
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    let total = names.len();
    names.truncate(limit);
    let paths: Vec<FilePath> = names.iter().filter_map(|n| folder.join(n)).collect();
    let mut entries: Vec<Entry> = entries_at(target, &paths)
        .await?
        .into_iter()
        .map(|(_, entry)| entry)
        .collect();
    entries.sort_by(|a, b| {
        let folder =
            |e: &Entry| e.kind != EntryKind::Directory && e.target != Some(EntryKind::Directory);
        folder(a)
            .cmp(&folder(b))
            .then_with(|| by_name(&a.name, &b.name))
    });
    Ok(Listing {
        entries,
        total,
        more: output.cut,
    })
}

/// The entries at `paths`, in order, with what each link points to; one that has gone is left out.
async fn entries_at(
    target: Target<'_>,
    paths: &[FilePath],
) -> Result<Vec<(FilePath, Entry)>, FileError> {
    let stats = stat_all(target, paths, false).await?;
    let links: Vec<FilePath> = paths
        .iter()
        .zip(&stats)
        .filter(|(_, stat)| stat.is_some_and(|s| s.kind == EntryKind::Link))
        .map(|(path, _)| path.clone())
        .collect();
    let targets = stat_all(target, &links, true).await?;
    let mut followed = links.iter().zip(targets);
    Ok(paths
        .iter()
        .zip(stats)
        .filter_map(|(path, stat)| {
            let stat = stat?;
            let pointed = (stat.kind == EntryKind::Link)
                .then(|| {
                    followed
                        .find(|(link, _)| *link == path)
                        .and_then(|(_, target)| target)
                })
                .flatten();
            let entry = Entry {
                name: path.name()?.to_owned(),
                kind: stat.kind,
                target: pointed.map(|t| t.kind),
                size: pointed.map_or(stat.size, |t| t.size),
                modified: stat.modified,
            };
            Some((path.clone(), entry))
        })
        .collect())
}

/// What a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The entries and their paths, at most the limit asked for.
    pub entries: Vec<(FilePath, Entry)>,
    /// The search stopped at a limit, so there may be more.
    pub more: bool,
}

/// The entries below `folder` whose name contains `text` (ignoring case), at most `limit`.
/// Those that `hidden` names are left out and do not count.
///
/// It stops after `SEARCH_TIME` or `MAX_SEARCH_OUTPUT` and answers with what it has.
///
/// # Errors
///
/// When a command is missing, or fails before it finds anything.
pub async fn search(
    target: Target<'_>,
    folder: &FilePath,
    text: &str,
    limit: usize,
    hidden: impl Fn(&FilePath) -> bool,
) -> Result<Found, FileError> {
    let command = search_command(folder, text);
    let ExecStream {
        input,
        output,
        error,
        exit,
    } = open(target, &command).await?;
    drop(input);
    let mut found = Vec::new();
    let reading = read_both(&mut found, output, error, MAX_SEARCH_OUTPUT);
    let finished = tokio::time::timeout(SEARCH_TIME, reading).await;
    let cut = !matches!(finished, Ok(Ok(_)));
    if let Ok(Ok(stderr)) = finished {
        // `find` exits 1 when it may not enter a folder; the rest is still found.
        match exit.await {
            ExitStatus::CommandNotFound => return Err(not_found(&command)),
            ExitStatus::Exited(0) => {}
            ExitStatus::Exited(_) | ExitStatus::Failed(_) => {
                let failed = FileError::failed(error_text(&stderr));
                let denied = matches!(
                    failed,
                    FileError::Failed {
                        failure: Failure::PermissionDenied,
                        ..
                    }
                );
                if found.is_empty() && !denied {
                    return Err(failed);
                }
            }
        }
    }
    let (paths, over) = first_shown(parse_found(&found, folder), limit, hidden);
    Ok(Found {
        entries: entries_at(target, &paths).await?,
        more: cut || over,
    })
}

/// The first `limit` of `paths` that are not `hidden`, and whether there are more.
fn first_shown(
    mut paths: Vec<FilePath>,
    limit: usize,
    hidden: impl Fn(&FilePath) -> bool,
) -> (Vec<FilePath>, bool) {
    paths.retain(|path| !hidden(path));
    let over = paths.len() > limit;
    paths.truncate(limit);
    (paths, over)
}

fn batches(paths: &[FilePath]) -> Vec<&[FilePath]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut bytes = 0;
    for (index, path) in paths.iter().enumerate() {
        let cost = "&command=".len()
            + form_urlencoded::byte_serialize(path.as_str().as_bytes())
                .map(str::len)
                .sum::<usize>();
        if index > start && (index - start >= STAT_BATCH || bytes + cost > STAT_BATCH_BYTES) {
            out.extend(paths.get(start..index));
            start = index;
            bytes = 0;
        }
        bytes += cost;
    }
    if start < paths.len() {
        out.extend(paths.get(start..));
    }
    out
}

/// What each of `paths` is, in order; `None` for one that does not exist. `follow` reads what a
/// link points to instead of the link.
///
/// # Errors
///
/// When `stat` is missing, or the stream cannot be opened.
pub async fn stat_all(
    target: Target<'_>,
    paths: &[FilePath],
    follow: bool,
) -> Result<Vec<Option<Stat>>, FileError> {
    let mut all = Vec::with_capacity(paths.len());
    for group in batches(paths).chunks(STAT_CONCURRENCY) {
        let answers =
            futures_util::future::join_all(group.iter().map(|b| stat_batch(target, b, follow)))
                .await;
        for answer in answers {
            all.extend(answer?);
        }
    }
    Ok(all)
}

async fn stat_batch(
    target: Target<'_>,
    batch: &[FilePath],
    follow: bool,
) -> Result<Vec<Option<Stat>>, FileError> {
    // `stat` exits 1 when a path has gone; the others are still printed.
    let output = run(target, &stat_command(batch, follow), usize::MAX).await?;
    Ok(parse_stats(&output.stdout, batch))
}

/// What `path` is; `None` when it does not exist. Links are not followed.
///
/// # Errors
///
/// When the command fails or its answer does not describe this path.
pub async fn stat(target: Target<'_>, path: &FilePath) -> Result<Option<Stat>, FileError> {
    let command = stat_command(std::slice::from_ref(path), false);
    let output = run(target, &command, usize::MAX).await?;
    match output.status {
        ExitStatus::Exited(0) => parse_stat_line(&output.stdout, path.as_str().as_bytes())
            .filter(|(_, rest)| rest.is_empty())
            .map(|(stat, _)| Some(stat))
            .ok_or_else(|| FileError::Protocol(format!("invalid stat result for {path}"))),
        ExitStatus::Exited(1)
            if output.stdout.is_empty()
                && output.stderr.starts_with("stat:")
                && output.stderr.ends_with(": No such file or directory") =>
        {
            Ok(None)
        }
        ExitStatus::Failed(message) if output.stderr.is_empty() => Err(FileError::failed(message)),
        ExitStatus::Exited(_) | ExitStatus::Failed(_) => Err(FileError::failed(output.stderr)),
        ExitStatus::CommandNotFound => Err(not_found(&command)),
    }
}

/// Who may do what with `path`.
///
/// # Errors
///
/// When the path does not exist or a command fails.
pub async fn rights(target: Target<'_>, path: &FilePath) -> Result<Rights, FileError> {
    let output = succeed(target, &rights_command(path), MAX_ERROR).await?;
    let printed = String::from_utf8_lossy(&output);
    parse_rights(&printed).ok_or_else(|| FileError::Protocol(format!("stat printed {printed:?}")))
}

fn parse_rights(printed: &str) -> Option<Rights> {
    let (ids, mode) = printed.trim().split_once(' ')?;
    let (owner, group) = ids.split_once(':')?;
    Some(Rights {
        owner: owner.parse().ok()?,
        group: group.parse().ok()?,
        mode: u32::from_str_radix(mode, 8).ok()?,
    })
}

/// `path` with every link in it resolved.
///
/// # Errors
///
/// When the path does not exist or a command fails.
pub async fn resolve(target: Target<'_>, path: &FilePath) -> Result<FilePath, FileError> {
    // `readlink -f` fails without a word when a folder on the way does not exist.
    let output = succeed(target, &resolve_command(path), MAX_PATH + 1)
        .await
        .map_err(|e| match e {
            FileError::Failed { message, .. } if message.is_empty() => FileError::Failed {
                failure: Failure::NotFound,
                message: format!("{path}: No such file or directory"),
            },
            FileError::Cluster(_)
            | FileError::CommandNotFound(_)
            | FileError::Failed { .. }
            | FileError::NotAFile(_)
            | FileError::TooLarge { .. }
            | FileError::TooLong(_)
            | FileError::Left { .. }
            | FileError::Changed
            | FileError::Protocol(_) => e,
        })?;
    let text = String::from_utf8_lossy(&output);
    let text = text.strip_suffix('\n').unwrap_or(&text);
    FilePath::parse(text).ok_or_else(|| FileError::Protocol(format!("readlink printed {text:?}")))
}

/// Each of `paths` with every link in it resolved, by one command; `None` for one that does not
/// exist or that the container's user may not reach.
///
/// # Errors
///
/// [`FileError::CommandNotFound`] without `find`, [`FileError::Protocol`] when its output does not
/// read, or when the command fails.
pub async fn real_paths(
    target: Target<'_>,
    paths: &[FilePath],
) -> Result<Vec<Option<FilePath>>, FileError> {
    let cap = paths.len() * 2 * (MAX_PATH + 1);
    // `find` exits with 1 when one of the paths does not exist, and prints the others.
    let output = run(target, &real_paths_command(paths), cap).await?;
    if let ExitStatus::Failed(message) = output.status {
        return Err(FileError::failed(message));
    }
    let real = parse_real_paths(&output.stdout, paths).filter(|_| !output.cut);
    real.ok_or_else(|| {
        FileError::Protocol("where the paths and the mounts really are does not read".to_owned())
    })
}

/// The folder the container's program starts in.
///
/// # Errors
///
/// When the command is missing or fails.
pub async fn working_dir(target: Target<'_>) -> Result<FilePath, FileError> {
    let output = succeed(target, &working_dir_command(), MAX_PATH + 1).await?;
    let text = String::from_utf8_lossy(&output);
    let text = text.strip_suffix('\n').unwrap_or(&text);
    FilePath::parse(text).ok_or_else(|| FileError::Protocol(format!("readlink printed {text:?}")))
}

/// A file being read: its size, then its bytes as they arrive.
pub struct Download {
    /// Its size in bytes.
    pub size: u64,
    /// Its contents, `size` bytes in all; the stream to the container closes after the last.
    pub body: Pin<Box<dyn Stream<Item = Result<Vec<u8>, std::io::Error>> + Send>>,
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// Starts reading the regular file `path` out of a tar archive of it.
///
/// Refused with [`FileError::TooLarge`] past `limit` bytes before any of it is read. Links are
/// archived as links, so resolve `path` first ([`resolve`]).
///
/// # Errors
///
/// When the file is missing or not a file, too large, or a command fails.
pub async fn download(
    target: Target<'_>,
    path: &FilePath,
    limit: u64,
) -> Result<Download, FileError> {
    let command = pack_command(path).ok_or(FileError::NotAFile(EntryKind::Directory))?;
    let ExecStream {
        input,
        output,
        error,
        exit,
    } = open(target, &command).await?;
    drop(input);
    let errors = tokio::spawn(read_error(error));
    let mut output = BufReader::new(output);
    if output
        .fill_buf()
        .await
        .map_err(|e| FileError::Protocol(e.to_string()))?
        .is_empty()
    {
        let stderr = errors.await.unwrap_or_default();
        return Err(match exit.await {
            ExitStatus::CommandNotFound => not_found(&command),
            ExitStatus::Exited(0) => FileError::Protocol("the archive is empty".to_owned()),
            ExitStatus::Failed(message) if stderr.is_empty() => FileError::failed(message),
            ExitStatus::Exited(_) | ExitStatus::Failed(_) => FileError::failed(error_text(&stderr)),
        });
    }
    let (flag, size) = first_entry(&mut output).await?;
    match entry_kind(flag) {
        EntryKind::File => {}
        kind @ (EntryKind::Directory | EntryKind::Link | EntryKind::Other) => {
            return Err(FileError::NotAFile(kind));
        }
    }
    if size > limit {
        return Err(FileError::TooLarge { size, limit });
    }
    let state = (output, size, Some(exit));
    let body = futures_util::stream::unfold(state, |(mut output, left, exit)| async move {
        if left == 0 {
            drop(exit);
            return None;
        }
        let mut buffer = vec![0_u8; usize::try_from(left.min(64 * 1024)).unwrap_or(64 * 1024)];
        match output.read(&mut buffer).await {
            Ok(0) => Some((
                Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the file ended early",
                )),
                (output, 0, None),
            )),
            Ok(n) => {
                buffer.truncate(n);
                Some((Ok(buffer), (output, left - n as u64, exit)))
            }
            Err(e) => Some((Err(e), (output, 0, None))),
        }
    });
    Ok(Download {
        size,
        body: Box::pin(body),
    })
}

/// Starts reading a tar archive of the folder `path`, with links as links. The stream fails when
/// `tar` fails or writes more than `limit` bytes.
///
/// # Errors
///
/// When `path` is `/`, or the stream cannot be opened.
pub async fn archive(
    target: Target<'_>,
    path: &FilePath,
    limit: u64,
) -> Result<Pin<Box<dyn Stream<Item = Result<Vec<u8>, std::io::Error>> + Send>>, FileError> {
    let command = pack_command(path).ok_or(FileError::NotAFile(EntryKind::Directory))?;
    let ExecStream {
        input,
        output,
        error,
        exit,
    } = open(target, &command).await?;
    drop(input);
    let errors = tokio::spawn(read_error(error));
    let state = Some((output, errors, exit, 0_u64));
    Ok(Box::pin(futures_util::stream::unfold(
        state,
        move |state| async move {
            let (mut output, errors, exit, read) = state?;
            let mut buffer = vec![0_u8; 64 * 1024];
            match output.read(&mut buffer).await {
                Ok(0) => {
                    if exit.await == ExitStatus::Exited(0) {
                        return None;
                    }
                    let message = error_text(&errors.await.unwrap_or_default());
                    Some((Err(std::io::Error::other(message)), None))
                }
                Ok(n) => {
                    buffer.truncate(n);
                    let read = read + n as u64;
                    if read > limit {
                        let error = FileError::TooLarge { size: read, limit };
                        return Some((Err(std::io::Error::other(error.to_string())), None));
                    }
                    Some((Ok(buffer), Some((output, errors, exit, read))))
                }
                Err(e) => Some((Err(e), None)),
            }
        },
    )))
}

/// Reads the regular file `path` whole, up to `limit` bytes.
///
/// # Errors
///
/// As [`download`].
pub async fn read(target: Target<'_>, path: &FilePath, limit: u64) -> Result<Vec<u8>, FileError> {
    let download = download(target, path, limit).await?;
    let mut out = Vec::with_capacity(usize::try_from(download.size).unwrap_or(0));
    let mut body = download.body;
    while let Some(chunk) = body.next().await {
        out.extend(chunk.map_err(|e| FileError::Protocol(e.to_string()))?);
    }
    Ok(out)
}

/// Writes `body`, `size` bytes, as the file `path`, through a folder beside it. What is at `path`
/// is refused, or replaced with `replace`: the new file then has its owner, group and permission
/// bits.
///
/// A write that breaks off, or a full volume, leaves `path` as it was, and a program that reads it
/// never sees half of it. A user who may not give the file to its owner becomes the owner.
///
/// `later` gives the connection for what follows the last byte of `body`, which can come long after
/// the first.
///
/// # Errors
///
/// When `body` is not `size` bytes or fails, something is at `path` that is not to be replaced, or
/// a command fails.
pub async fn upload<E: std::fmt::Display + Send>(
    target: Target<'_>,
    path: &FilePath,
    size: u64,
    body: Pin<Box<dyn Stream<Item = Result<Vec<u8>, E>> + Send + '_>>,
    replace: bool,
    later: impl Future<Output = Arc<dyn Cluster>> + Send,
) -> Result<(), FileError> {
    let staged = Staged::beside(target, path).await?;
    let unpacked = unpack(target, &staged, size, body).await;
    let cluster = later.await;
    let target = Target {
        cluster: cluster.as_ref(),
        ..target
    };
    let written = async {
        unpacked?;
        if replace && stat(target, path).await?.is_some() {
            let rights = rights(target, path).await?;
            let owner = format!("{}:{}", rights.owner, rights.group);
            match succeed(target, &owner_command(&staged.entry, &owner), 0).await {
                Ok(_)
                | Err(FileError::Failed {
                    failure: Failure::PermissionDenied,
                    ..
                }) => {}
                Err(error) => return Err(error),
            }
            let mode = format!("{:o}", rights.mode);
            succeed(target, &mode_command(&staged.entry, &mode), 0).await?;
        }
        staged.place(target, path, replace).await
    }
    .await;
    staged.clean(target, written).await
}

/// Writes `body` as the entry of `staged`, inside a tar archive on standard input.
async fn unpack<E: std::fmt::Display + Send>(
    target: Target<'_>,
    staged: &Staged,
    size: u64,
    mut body: Pin<Box<dyn Stream<Item = Result<Vec<u8>, E>> + Send + '_>>,
) -> Result<(), FileError> {
    let name = staged.entry.name().unwrap_or_default();
    let command = unpack_command(&staged.folder);
    let ExecStream {
        mut input,
        output,
        error,
        exit,
    } = open(target, &command).await?;
    let modified = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let write = async {
        input
            .write_all(&file_header(name, size, modified, 0o644))
            .await
            .map_err(|e| FileError::failed(e.to_string()))?;
        let mut sent = 0_u64;
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| FileError::Protocol(e.to_string()))?;
            sent += chunk.len() as u64;
            if sent > size {
                return Err(FileError::Protocol("more bytes than announced".to_owned()));
            }
            input
                .write_all(&chunk)
                .await
                .map_err(|e| FileError::failed(e.to_string()))?;
        }
        if sent != size {
            return Err(FileError::Protocol(format!(
                "{sent} bytes of the {size} announced"
            )));
        }
        input
            .write_all(&archive_end(size))
            .await
            .map_err(|e| FileError::failed(e.to_string()))?;
        input
            .shutdown()
            .await
            .map_err(|e| FileError::failed(e.to_string()))?;
        drop(input);
        Ok(())
    };
    let sending = write_until_exit(exit, write);
    let ((status, written), _, stderr) =
        tokio::join!(sending, read_error(output), read_error(error));
    // A missing tar or a failed unpack says more than the broken pipe it leaves the writer.
    match status {
        ExitStatus::CommandNotFound => Err(not_found(&command)),
        ExitStatus::Exited(0) => written,
        ExitStatus::Exited(_) | ExitStatus::Failed(_) if !stderr.is_empty() => {
            Err(FileError::failed(error_text(&stderr)))
        }
        ExitStatus::Exited(_) => written.and_then(|()| Err(FileError::failed(String::new()))),
        ExitStatus::Failed(message) => written.and_then(|()| Err(FileError::failed(message))),
    }
}

/// Makes the folder `path`.
///
/// # Errors
///
/// When something of that name exists or the command fails.
pub async fn make_dir(target: Target<'_>, path: &FilePath) -> Result<(), FileError> {
    succeed(target, &make_dir_command(path), 0).await.map(drop)
}

/// How an entry gets to its new path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// It leaves the old one, within one mount.
    Rename,
    /// It leaves the old one, for another mount.
    Move,
    /// It stays at the old one too.
    Copy,
}

/// Moves or copies `from` to `to`. What is at `to` is refused, or replaced with `replace`.
///
/// A copy, and a move from another mount, writes beside `to` first and takes the name `to` when
/// all of it is there. So a command that Zeabur no longer waits for never changes `to`, and a move
/// deletes `from` last.
///
/// # Errors
///
/// When `to` exists and is not to be replaced, `from` does not exist, or a command fails.
/// [`FileError::Changed`] when `from` changed while a move copied it, [`FileError::TooLong`] when
/// the copy still runs after `COPY_TIME`, and [`FileError::Left`] with what a replacement left
/// beside `to`.
pub async fn transfer(
    target: Target<'_>,
    how: Transfer,
    from: &FilePath,
    to: &FilePath,
    replace: bool,
) -> Result<(), FileError> {
    if !replace && stat(target, to).await?.is_some() {
        return Err(exists(to));
    }
    if stat(target, from).await?.is_none() {
        return Err(FileError::Failed {
            failure: Failure::NotFound,
            message: format!("{from}: No such file or directory"),
        });
    }
    if how == Transfer::Rename {
        return place(target, from, to, &rename_command(from, to), replace).await;
    }
    let staged = Staged::beside(target, to).await?;
    let copied = async {
        let before = versions(target, how, from).await?;
        succeed(target, &copy_command(from, &staged.entry), 0).await?;
        let after = versions(target, how, from).await?;
        Ok::<_, FileError>(before == after)
    };
    let Ok(copied) = tokio::time::timeout(COPY_TIME, copied).await else {
        // The container still writes the entry.
        return Err(FileError::TooLong(COPY_TIME));
    };
    let placed = async {
        if !copied? {
            return Err(FileError::Changed);
        }
        staged.place(target, to, replace).await
    }
    .await;
    staged.clean(target, placed).await?;
    match how {
        Transfer::Move => remove(target, from).await,
        Transfer::Copy | Transfer::Rename => Ok(()),
    }
}

/// What tells whether a move may delete `from` after it copied it.
async fn versions(
    target: Target<'_>,
    how: Transfer,
    from: &FilePath,
) -> Result<Vec<u8>, FileError> {
    match how {
        Transfer::Move => {
            let versions = succeed(target, &versions_command(from), MAX_NAMES_OUTPUT).await?;
            // A listing that was cut can hide a change.
            if versions.len() >= MAX_NAMES_OUTPUT {
                return Err(FileError::failed(format!(
                    "{from}: too many files to compare"
                )));
            }
            Ok(versions)
        }
        Transfer::Copy | Transfer::Rename => Ok(Vec::new()),
    }
}

/// A new folder beside a path, with one entry that gets the path's name.
struct Staged {
    folder: FilePath,
    entry: FilePath,
}

impl Staged {
    async fn beside(target: Target<'_>, path: &FilePath) -> Result<Self, FileError> {
        let folder = beside(path, "new")?;
        let entry = path
            .name()
            .and_then(|name| folder.join(name))
            .ok_or_else(|| FileError::Protocol(format!("{path} is too long a path")))?;
        succeed(target, &make_private_dir_command(&folder), 0).await?;
        Ok(Self { folder, entry })
    }

    /// Puts the entry at `path`.
    async fn place(
        &self,
        target: Target<'_>,
        path: &FilePath,
        replace: bool,
    ) -> Result<(), FileError> {
        let folder = path.parent().unwrap_or_else(FilePath::root);
        let command = move_into_command(&self.entry, &folder);
        place(target, &self.entry, path, &command, replace).await
    }

    /// Deletes the folder. `done` says more than a failed clean-up.
    async fn clean(
        &self,
        target: Target<'_>,
        done: Result<(), FileError>,
    ) -> Result<(), FileError> {
        let _cleaned = remove(target, &self.folder).await;
        done
    }
}

/// Puts `from` at `to` with `command`, which leaves what is at `to`. With `replace`, a file takes
/// the place of a file in one step, and anything else is set aside until `from` is there.
async fn place(
    target: Target<'_>,
    from: &FilePath,
    to: &FilePath,
    command: &[String],
    replace: bool,
) -> Result<(), FileError> {
    let taken = if replace {
        stat(target, to).await?
    } else {
        None
    };
    let Some(taken) = taken else {
        return put(target, from, to, command).await;
    };
    let is_file = |stat: &Stat| stat.kind == EntryKind::File;
    if is_file(&taken) && stat(target, from).await?.is_some_and(|s| is_file(&s)) {
        return succeed(target, &swap_command(from, to), 0).await.map(drop);
    }
    let old = beside(to, "replaced")?;
    put(target, to, &old, &rename_command(to, &old)).await?;
    let Err(error) = put(target, from, to, command).await else {
        return remove(target, &old).await;
    };
    match put(target, &old, to, &rename_command(&old, to)).await {
        Ok(()) => Err(error),
        Err(_) => Err(FileError::Left {
            error: Box::new(error),
            at: vec![old],
        }),
    }
}

/// Runs `command`, which renames `from` to `to` unless something is there. Some versions of `mv`
/// then end without an error.
async fn put(
    target: Target<'_>,
    from: &FilePath,
    to: &FilePath,
    command: &[String],
) -> Result<(), FileError> {
    let done = succeed(target, command, 0).await;
    if stat(target, from).await?.is_some() && stat(target, to).await?.is_some() {
        return Err(exists(to));
    }
    done.map(drop)
}

fn exists(path: &FilePath) -> FileError {
    FileError::Failed {
        failure: Failure::Exists,
        message: format!("{path} exists"),
    }
}

/// A path in the folder of `path` that nothing has, for a file Zeabur makes and removes.
fn beside(path: &FilePath, what: &str) -> Result<FilePath, FileError> {
    let folder = path.parent().unwrap_or_else(FilePath::root);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    folder
        .join(&format!(".zeabur-{what}-{stamp}"))
        .ok_or_else(|| FileError::Protocol(format!("{folder} is too long a path")))
}

/// Refuses `path` when it holds more than `limit` bytes of files.
///
/// # Errors
///
/// [`FileError::TooLarge`], or when a command is missing or fails.
pub async fn within(target: Target<'_>, path: &FilePath, limit: u64) -> Result<(), FileError> {
    let output = run(target, &sizes_command(path), MAX_SIZES_OUTPUT).await?;
    let size = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.parse::<u64>().ok())
        .fold(0, u64::saturating_add);
    if output.cut || size > limit {
        return Err(FileError::TooLarge { size, limit });
    }
    Ok(())
}

/// Deletes `path`, a folder with everything in it.
///
/// # Errors
///
/// When the command fails.
pub async fn remove(target: Target<'_>, path: &FilePath) -> Result<(), FileError> {
    succeed(target, &remove_command(path), 0).await.map(drop)
}

/// Reads the name, contents and mode of a single file for the in-memory cluster.
///
/// # Errors
///
/// When the archive is not one file.
#[cfg(feature = "memory")]
pub(crate) async fn read_archive(
    input: &mut (impl AsyncRead + Unpin + ?Sized),
) -> Result<(String, Vec<u8>, u32), FileError> {
    let mut name = None;
    loop {
        let block = read_block(input).await?;
        let (kind, size) = parse_header(&block)?;
        let length =
            usize::try_from(size).map_err(|e| FileError::Protocol(format!("too large ({e})")))?;
        let mut data = vec![0_u8; length + padding(size)];
        input
            .read_exact(&mut data)
            .await
            .map_err(|e| FileError::Protocol(format!("the archive ended early ({e})")))?;
        data.truncate(length);
        if kind == b'L' {
            let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
            name = Some(String::from_utf8_lossy(data.get(..end).unwrap_or_default()).into_owned());
            continue;
        }
        let short = block.get(..100).unwrap_or_default();
        let end = short.iter().position(|b| *b == 0).unwrap_or(short.len());
        let name = name.unwrap_or_else(|| {
            String::from_utf8_lossy(short.get(..end).unwrap_or_default()).into_owned()
        });
        let mode = Header::from_byte_slice(&block)
            .mode()
            .map_err(|e| FileError::Protocol(e.to_string()))?;
        return Ok((name, data, mode));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(p: &str) -> FilePath {
        FilePath::parse(p).unwrap()
    }

    const ODD: [&str; 8] = [
        "-rf",
        "--help",
        "with space",
        "line\nbreak",
        "quote'\"`$(x)",
        "日本語.txt",
        "tab\tand;semicolon|pipe&",
        "*?[glob]",
    ];

    #[test]
    fn paths_are_absolute_and_never_climb() {
        assert_eq!(path("/data//uploads/").as_str(), "/data/uploads");
        assert_eq!(path("/").as_str(), "/");
        for bad in ["", "data", "/data/../etc", "/./data", "/a\0b", "../x"] {
            assert_eq!(FilePath::parse(bad), None, "{bad:?}");
        }
        assert_eq!(path("/data/a").parent(), Some(path("/data")));
        assert_eq!(path("/data").parent(), Some(FilePath::root()));
        assert_eq!(FilePath::root().parent(), None);
        assert_eq!(path("/data/a b").name(), Some("a b"));
        assert!(path("/data/x").is_within(&path("/data")));
        assert!(!path("/database").is_within(&path("/data")));
        assert!(path("/anything").is_within(&FilePath::root()));
        assert_eq!(path("/data").join(".."), None);
        assert_eq!(path("/data").join("a/b"), None);
    }

    /// Every odd name stays one argument of its own, after the options; none can become an
    /// option (`-rf`) or be split, quoted or expanded, since there is no shell.
    #[test]
    fn odd_names_stay_single_arguments() {
        let folder = path("/data");
        for name in ODD {
            assert!(valid_name(name), "{name:?}");
            let file = folder.join(name).unwrap();
            for command in [
                stat_command(std::slice::from_ref(&file), false),
                resolve_command(&file),
                pack_command(&file).unwrap(),
                make_dir_command(&file),
                move_into_command(&file, &folder),
                versions_command(&file),
                rename_command(&file, &folder.join("new").unwrap()),
                copy_command(&file, &folder.join("new").unwrap()),
                sizes_command(&file),
                remove_command(&file),
            ] {
                let arg = command.iter().find(|a| a.ends_with(name)).unwrap();
                assert!(arg.starts_with('/') || arg.starts_with("./"), "{command:?}");
                assert_ne!(command.first().map(String::as_str), Some("sh"));
                assert!(
                    !command
                        .iter()
                        .any(|a| a == "-c" && command.first().unwrap() == "sh")
                );
            }
            assert_eq!(
                pack_command(&file).unwrap(),
                ["tar", "-c", "-f", "-", "-C", "/data", &format!("./{name}")]
            );
            assert_eq!(
                remove_command(&file),
                ["rm", "-r", "-f", "--", file.as_str()]
            );
        }
    }

    #[test]
    fn find_names_are_read_up_to_nul_whatever_they_hold() {
        let folder = path("/data");
        let mut output = Vec::new();
        for name in ODD {
            output.extend_from_slice(format!("/data/./{name}\0").as_bytes());
        }
        output.extend_from_slice(b"/elsewhere/x\0");
        assert_eq!(parse_names(&output, &folder), ODD);
        assert_eq!(
            names_command(&FilePath::root()).get(1).map(String::as_str),
            Some("/.")
        );
        assert_eq!(
            parse_names(b"/./etc\0/./bin\0", &FilePath::root()),
            ["etc", "bin"]
        );
    }

    #[test]
    fn a_hidden_path_takes_no_place_among_what_a_search_shows() {
        let hidden = |p: &FilePath| p.as_str().starts_with("/config/..");
        let found = |names: &[&str]| names.iter().map(|n| path(n)).collect::<Vec<_>>();
        let all = found(&[
            "/config/..data/a",
            "/config/a",
            "/config/..data/b",
            "/config/b",
        ]);
        assert_eq!(
            first_shown(all.clone(), 2, hidden),
            (found(&["/config/a", "/config/b"]), false)
        );
        assert_eq!(first_shown(all, 1, hidden), (found(&["/config/a"]), true));
    }

    #[test]
    fn a_search_takes_the_text_as_it_is_and_skips_the_kernels_folders() {
        let command = search_command(&path("/data"), r"a*[1]?\");
        assert_eq!(
            command,
            [
                "find",
                "/data/.",
                "-mindepth",
                "1",
                "-iname",
                r"*a\*\[1\]\?\\*",
                "-print0"
            ]
        );
        let root = search_command(&FilePath::root(), "x");
        assert!(
            ["/./proc", "/./sys", "/./dev"]
                .iter()
                .all(|k| root.iter().any(|a| a == k))
        );
        // The last path was cut by the limit.
        assert_eq!(
            parse_found(b"/data/./a b/c\0/data/./-rf\0/data/./cu", &path("/data")),
            [path("/data/a b/c"), path("/data/-rf")]
        );
        assert_eq!(
            parse_found(b"/./etc/hosts\0", &FilePath::root()),
            [path("/etc/hosts")]
        );
    }

    #[test]
    fn a_real_path_is_never_taken_for_that_of_another_path() {
        let asked = [path("/srv/missing"), path("/var/run/app"), path("/closed")];
        let real = |p: &str| Some(path(p));
        assert_eq!(
            parse_real_paths(b"/var/run/app\0/run/app\n/closed\0", &asked),
            Some(vec![None, real("/run/app"), None])
        );
        assert_eq!(parse_real_paths(b"", &asked), Some(vec![None, None, None]));
        // A line break in a real path, and in a path asked for.
        assert_eq!(
            parse_real_paths(b"/a\0/x\n/c\n/b\0/b\n", &[path("/a"), path("/b")]),
            Some(vec![real("/x\n/c"), real("/b")])
        );
        // "/a" resolves to "/x" before "/y\n/b", or to "/x\n/y" before "/b".
        let unsure = [path("/a"), path("/y\n/b"), path("/b")];
        for output in [
            b"/a\0/x\n/y\n/b\0/b\n".as_slice(),
            b"/closed\0/closed\n/var/run/app\0/run/app\n",
            b"/other\0/other\n",
            b"/var/run/app\0/run/app",
            b"/var/run/app\0relative\n",
            b"/run/app\n",
        ] {
            assert_eq!(parse_real_paths(output, &unsure), None);
            assert_eq!(parse_real_paths(output, &asked), None);
        }
    }

    /// A name holding a line break that looks like another entry cannot shift or invent one.
    #[test]
    fn stat_lines_must_end_with_the_path_asked_for() {
        let spoof = "a\n81a4 9 0 b";
        let paths = [
            path("/data").join(spoof).unwrap(),
            path("/data/b"),
            path("/data/gone"),
            path("/data/c"),
        ];
        let output =
            format!("81a4 3 100 /data/{spoof}\n41ed 4096 200 /data/b\na1ff 7 300 /data/c\n");
        let stats = parse_stats(output.as_bytes(), &paths);
        assert_eq!(
            stats,
            [
                Some(Stat {
                    kind: EntryKind::File,
                    size: 3,
                    modified: 100
                }),
                Some(Stat {
                    kind: EntryKind::Directory,
                    size: 4096,
                    modified: 200
                }),
                None,
                Some(Stat {
                    kind: EntryKind::Link,
                    size: 7,
                    modified: 300
                }),
            ]
        );
    }

    #[test]
    fn unicode_stat_batches_fit_the_exec_uri() {
        let paths: Vec<_> = (0..95)
            .map(|i| path(&format!("/data/{}{i:02}", "檔".repeat(80))))
            .collect();
        let request = kube::core::Request::new("/api/v1/namespaces/shop/pods".to_owned());
        let split = batches(&paths);
        for batch in &split {
            let params = kube::api::AttachParams::default()
                .container("web")
                .stdin(true);
            let exec = request
                .exec("web", stat_command(batch, true), &params)
                .unwrap();
            let (_, paths) = exec
                .uri()
                .query()
                .unwrap()
                .split_once("&command=--")
                .unwrap();
            assert!(paths.len() <= STAT_BATCH_BYTES);
        }
        assert_eq!(split.concat(), paths);
    }

    #[test]
    fn stat_batches_keep_every_path_once_and_in_order() {
        let paths: Vec<FilePath> = (0..450).map(|i| path(&format!("/d/{i:0200}"))).collect();
        let split = batches(&paths);
        assert!(split.iter().all(|b| b.len() <= STAT_BATCH));
        assert!(
            split
                .iter()
                .all(|b| b.iter().map(|p| p.0.len() + 1).sum::<usize>() <= STAT_BATCH_BYTES + 300)
        );
        assert_eq!(split.concat(), paths);
        assert_eq!(batches(&[]), Vec::<&[FilePath]>::new());
    }

    #[tokio::test]
    async fn an_archive_written_reads_back_with_long_and_odd_names() {
        let long = "x".repeat(200);
        for name in ODD.iter().copied().chain([long.as_str()]) {
            let data = b"hello\0world".repeat(100);
            let mut archive = file_header(name, data.len() as u64, 0, 0o644);
            archive.extend_from_slice(&data);
            archive.extend(archive_end(data.len() as u64));
            assert_eq!(archive.len() % BLOCK, 0);
            let (read, contents, mode) = read_archive(&mut archive.as_slice()).await.unwrap();
            assert_eq!(mode, 0o644);
            assert_eq!(read, name);
            assert_eq!(contents, data);
            let (kind, size) = first_entry(&mut archive.as_slice()).await.unwrap();
            assert_eq!((kind, size), (b'0', data.len() as u64));
            let mut upstream = tar::Archive::new(archive.as_slice());
            let mut entry = upstream.entries().unwrap().next().unwrap().unwrap();
            assert_eq!(entry.path_bytes().as_ref(), name.as_bytes());
            let mut contents = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut contents).unwrap();
            assert_eq!(contents, data);
        }
    }

    #[test]
    fn a_header_reads_back_and_a_wrong_checksum_is_refused() {
        let mut block = *header(b"a.txt", 5, EntryType::Regular, 0, 0o644).as_bytes();
        assert_eq!(parse_header(&block).unwrap(), (b'0', 5));
        if let Some(byte) = block.get_mut(0) {
            *byte = b'b';
        }
        assert!(matches!(
            parse_header(&block),
            Err(FileError::Protocol(message)) if message.contains("checksum")
        ));
    }

    #[test]
    fn failures_are_told_by_the_words_of_coreutils_and_busybox() {
        for (message, failure) in [
            ("find: '/x/.': No such file or directory", Failure::NotFound),
            (
                "tar: ./a: Cannot open: Permission denied",
                Failure::PermissionDenied,
            ),
            (
                "mkdir: can't create directory '/c/x': Read-only file system",
                Failure::ReadOnly,
            ),
            (
                "mkdir: cannot create directory '/d/x': File exists",
                Failure::Exists,
            ),
            (
                "stat: cannot stat '/data': Permission denied",
                Failure::PermissionDenied,
            ),
            ("weird", Failure::Other),
        ] {
            assert_eq!(Failure::of(message), failure, "{message}");
        }
    }
}
