//! Packs a folder as the gzip tar Zeabur Builder builds (`docs/archive-source.md` in its
//! repository): the files `.gitignore` and `.dockerignore` leave in, and no `.git`.
//!
//! The web interface packs with its own code (`web/src/lib/pack`). `fixtures/source-trees.json`
//! holds the cases that both must pack the same way.
//!
//! A `.gitignore` applies to its own folder and below, as Git reads it [gitignore]: a pattern
//! cannot bring back something below a folder that is left out. A `.dockerignore` counts only at
//! the top, as Docker reads it [patternmatcher]: every pattern starts at the top, also covers
//! what is below a folder it matches, and an exception can bring that back. A path is left out
//! when either says so. As with `docker build` [buildfiles], a `.dockerignore` keeps no file from
//! the build that the build itself reads ([`build_reads`]). A folder without a file in it is left
//! out, as Git keeps none. A symbolic link stays when it points to a relative path inside the
//! folder, as the unpack rule requires; any other, and any file that is neither regular nor a
//! folder, is left out and counted.
//!
//! Nothing is packed when an ignore file cannot be read as UTF-8 text and a file in its folder
//! would stay, or when an entry that is not left out cannot be read or has a name that is not
//! UTF-8.
//!
//! # References
//!
//! - [gitignore] The Git Project, "gitignore: Specifies intentionally untracked files to
//!   ignore," pattern format. <https://git-scm.com/docs/gitignore#_pattern_format>
//! - [patternmatcher] Moby, `patternmatcher` v0.6.1, `patternmatcher.go` and
//!   `ignorefile/ignorefile.go`. <https://github.com/moby/patternmatcher/tree/v0.6.1>
//! - [buildfiles] Docker, `cli` v29.1.3, `TrimBuildFilesFromExcludes` in
//!   `cli/command/image/build/dockerignore.go`, and `BuildKit` v0.26.3, `ReadEntrypoint` in
//!   `frontend/dockerui/config.go`.
//!   <https://github.com/docker/cli/blob/v29.1.3/cli/command/image/build/dockerignore.go>
//!
//! [gitignore]: https://git-scm.com/docs/gitignore#_pattern_format
//! [patternmatcher]: https://github.com/moby/patternmatcher/tree/v0.6.1
//! [buildfiles]: https://github.com/docker/cli/blob/v29.1.3/cli/command/image/build/dockerignore.go

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::iter::Peekable;
use std::path::{Component, Path, PathBuf};
use std::str::Chars;
use std::{fs, io};

use flate2::Compression;
use flate2::write::GzEncoder;
use regex::Regex;

/// Most bytes the packed folder may take, as Zeabur Builder downloads at most.
pub(crate) const MAX_PACKED: u64 = 256 * 1024 * 1024;
/// Most bytes the files may take together once unpacked.
pub(crate) const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;

/// A folder, packed.
#[derive(Debug)]
pub(crate) struct Packed {
    /// The gzip tar.
    pub(crate) bytes: Vec<u8>,
    /// Files and links in it.
    pub(crate) files: usize,
    /// Entries left out because they were not regular files, folders or safe links.
    pub(crate) skipped: usize,
}

/// Why nothing was packed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PackError {
    /// The folder or an entry in it cannot be read: which, and why.
    Read(String),
    /// The name of this entry is not UTF-8.
    Name(String),
    /// The folder holds no file, or the ignore files leave all out.
    Empty,
    /// The files together are past the unpacked limit; the largest top-level entries, to leave
    /// out.
    Unpacked(Vec<(String, u64)>),
    /// The packed folder is past the limit; the largest top-level entries.
    Packed(Vec<(String, u64)>),
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(what) => write!(f, "can't read {what}"),
            Self::Name(path) => write!(
                f,
                "can't pack {path}: its name isn't UTF-8; rename it or leave it out in .gitignore"
            ),
            Self::Empty => write!(f, "there are no files to build"),
            Self::Unpacked(largest) => {
                write!(
                    f,
                    "the files add up to more than {} GiB; leave the large ones out in .gitignore",
                    MAX_UNPACKED >> 30
                )?;
                list(f, largest)
            }
            Self::Packed(largest) => {
                write!(
                    f,
                    "the folder packs to more than {} MiB; leave the large ones out in .gitignore",
                    MAX_PACKED >> 20
                )?;
                list(f, largest)
            }
        }
    }
}

fn list(f: &mut std::fmt::Formatter<'_>, largest: &[(String, u64)]) -> std::fmt::Result {
    largest
        .iter()
        .try_for_each(|(name, size)| write!(f, "\n  {name}  {} MiB", size >> 20))
}

/// The error for `path`, relative to the root, that cannot be read.
fn unreadable(path: &str) -> impl Fn(io::Error) -> PackError {
    let path = if path.is_empty() { "the folder" } else { path };
    move |error| {
        PackError::Read(if error.kind() == io::ErrorKind::InvalidData {
            format!("{path}: it isn't UTF-8 text")
        } else {
            format!("{path}: {error}")
        })
    }
}

fn joined(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The text of the ignore file at `path`, relative to `root`; none only when there is no such file.
fn ignore_file(root: &Path, path: &str) -> Result<Option<String>, PackError> {
    let full = root.join(path);
    match fs::read_to_string(&full) {
        // Git and Docker skip the byte order mark that some Windows editors write first.
        Ok(text) => Ok(Some(
            text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned(),
        )),
        // A link whose target is missing is there and cannot be read.
        Err(error) if error.kind() == io::ErrorKind::NotFound && !full.is_symlink() => Ok(None),
        Err(error) => Err(unreadable(path)(error)),
    }
}

struct Rule {
    pattern: Regex,
    negated: bool,
    directories_only: bool,
}

/// The rules of one `.gitignore` and the folder it sits in, relative to the root.
struct GitRules {
    base: String,
    list: Vec<Rule>,
}

fn git_rule(line: &str) -> Option<Rule> {
    if line.starts_with('#') {
        return None;
    }
    let line = without_trailing_spaces(line);
    let (negated, text) = negation(line);
    let (directories_only, text) = text
        .strip_suffix('/')
        .map_or((false, text), |rest| (true, rest));
    let above = if text.contains('/') { "" } else { "(?:.*/)?" };
    let body = glob(text.strip_prefix('/').unwrap_or(text), Syntax::Git)?;
    Some(Rule {
        pattern: Regex::new(&format!("(?s)^{above}{body}$")).ok()?,
        negated,
        directories_only,
    })
}

/// A pattern of a `.dockerignore`, which also matches everything below what it names.
fn docker_rule(line: &str) -> Option<Rule> {
    if line.starts_with('#') {
        return None;
    }
    let (negated, text) = negation(line.trim());
    let mut parts: Vec<&str> = Vec::new();
    for part in text.trim().split('/') {
        match part {
            "" | "." => {}
            // A pattern that starts above the folder matches nothing in it.
            ".." => drop(parts.pop()?),
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return None;
    }
    let body = glob(parts.join("/").trim(), Syntax::Docker)?;
    Some(Rule {
        pattern: Regex::new(&format!("(?s)^{body}(?:/.*)?$")).ok()?,
        negated,
        directories_only: false,
    })
}

fn negation(text: &str) -> (bool, &str) {
    text.strip_prefix('!')
        .map_or((false, text), |rest| (true, rest))
}

/// `line` without the spaces at its end, up to one that a backslash keeps.
fn without_trailing_spaces(line: &str) -> &str {
    let text = line.trim_end_matches(' ');
    let backslashes = text.len() - text.trim_end_matches('\\').len();
    let kept = usize::from(backslashes % 2 == 1 && text.len() < line.len());
    line.get(..text.len() + kept).unwrap_or(line)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Syntax {
    Git,
    Docker,
}

/// The regular expression for a glob; none when nothing can match it. `*` and `?` stay inside a
/// name. `**` crosses folders: for Git only as a whole name, for Docker anywhere.
fn glob(text: &str, syntax: Syntax) -> Option<String> {
    let docker = syntax == Syntax::Docker;
    let mut chars = text.chars().peekable();
    let mut out = String::new();
    // Docker compares a pattern such as `**.env` with the end of the path.
    if docker
        && let Some(end) = text.strip_prefix("**")
        && !end.is_empty()
        && !end.starts_with('/')
        && !end.contains(['*', '?', '[', ']', '\\'])
    {
        return Some(format!(".*{}", regex::escape(end)));
    }
    let mut starts_name = true;
    while let Some(c) = chars.next() {
        let whole = std::mem::replace(&mut starts_name, c == '/');
        match c {
            '*' => {
                let mut crosses = false;
                while !(docker && crosses) && chars.next_if_eq(&'*').is_some() {
                    crosses = true;
                }
                let next = chars.peek().copied();
                crosses &= docker || (whole && matches!(next, None | Some('/')));
                out.push_str(match next {
                    None if crosses => ".*",
                    Some(_) if crosses => {
                        starts_name = chars.next_if_eq(&'/').is_some();
                        "(?:.*/)?"
                    }
                    _ => "[^/]*",
                });
            }
            '?' => out.push_str("[^/]"),
            '[' => out.push_str(&class(&mut chars, syntax)?),
            '\\' => out.push_str(&literal(chars.next()?)),
            _ => out.push_str(&literal(c)),
        }
    }
    Some(out)
}

fn literal(c: char) -> String {
    regex::escape(c.encode_utf8(&mut [0; 4]))
}

/// The bracket expression after its `[`; none when it is not closed or names an unknown class.
fn class(chars: &mut Peekable<Chars<'_>>, syntax: Syntax) -> Option<String> {
    let negated = chars
        .next_if(|&c| c == '^' || (c == '!' && syntax == Syntax::Git))
        .is_some();
    let mut set = String::new();
    // The character that a `-` makes a range of.
    let mut low = None;
    loop {
        match chars.next()? {
            ']' if !set.is_empty() => break,
            ']' if syntax == Syntax::Docker => return None,
            '-' if low.is_some() && chars.peek().is_some_and(|&c| c != ']') => {
                let high = match chars.next()? {
                    '\\' => chars.next()?,
                    c => c,
                };
                // A range that runs backwards holds only its first character.
                if low.take() <= Some(high) {
                    set.push('-');
                    set.push_str(&literal(high));
                }
            }
            '[' if let Some(name) = named_class(chars) => {
                if !CLASSES.contains(&name.as_str()) {
                    return None;
                }
                set.extend(["[:", &name, ":]"]);
                low = None;
            }
            c => {
                let c = if c == '\\' { chars.next()? } else { c };
                set.push_str(&literal(c));
                low = Some(c);
            }
        }
    }
    let not = if negated { "^" } else { "" };
    Some(format!("[[{not}{set}]&&[^/]]"))
}

const CLASSES: [&str; 12] = [
    "alnum", "alpha", "blank", "cntrl", "digit", "graph", "lower", "print", "punct", "space",
    "upper", "xdigit",
];

/// The name in `[:name:]` after its first `[`; nothing is taken when it is not one.
fn named_class(chars: &mut Peekable<Chars<'_>>) -> Option<String> {
    let mut ahead = chars.clone();
    ahead.next_if_eq(&':')?;
    let name: String = ahead.by_ref().take_while(|&c| c != ']').collect();
    let name = name.strip_suffix(':')?.to_owned();
    *chars = ahead;
    Some(name)
}

/// What the last of `rules` that matches `path` decides: left out or not.
fn decided<'a>(
    rules: impl IntoIterator<Item = &'a Rule>,
    path: &str,
    is_dir: bool,
) -> Option<bool> {
    rules
        .into_iter()
        .filter(|rule| (!rule.directories_only || is_dir) && rule.pattern.is_match(path))
        .last()
        .map(|rule| !rule.negated)
}

/// Whether `sets`, shallowest first, leave out `path`, which is relative to the root.
fn ignored_by_git(sets: &[GitRules], path: &str, is_dir: bool) -> bool {
    sets.iter()
        .rev()
        .find_map(|set| decided(&set.list, relative_to(path, &set.base)?, is_dir))
        .unwrap_or_default()
}

fn relative_to<'a>(path: &'a str, base: &str) -> Option<&'a str> {
    if base.is_empty() {
        Some(path)
    } else {
        path.strip_prefix(base)?.strip_prefix('/')
    }
}

enum Entry {
    File { size: u64 },
    Link { target: PathBuf },
}

/// What goes in the archive, by path relative to the root.
struct Walk<'a> {
    root: &'a Path,
    docker: Vec<Rule>,
    git: Vec<GitRules>,
    entries: Vec<(String, Entry)>,
    skipped: usize,
}

/// Packs the folder `root`.
///
/// # Errors
///
/// When the folder, an ignore file or an entry to pack cannot be read, or the folder is past the
/// limits.
pub(crate) fn pack(root: &Path) -> Result<Packed, PackError> {
    let docker = ignore_file(root, ".dockerignore")?.unwrap_or_default();
    let mut walk = Walk {
        root,
        docker: docker.lines().filter_map(docker_rule).collect(),
        git: Vec::new(),
        entries: Vec::new(),
        skipped: 0,
    };
    walk.folder("", false)?;
    let Walk {
        mut entries,
        skipped,
        ..
    } = walk;
    if entries.is_empty() {
        return Err(PackError::Empty);
    }
    if entries.iter().map(|(_, entry)| entry.size()).sum::<u64>() > MAX_UNPACKED {
        return Err(PackError::Unpacked(largest(&entries)));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let bytes = archive(root, &entries)?;
    if bytes.len() as u64 > MAX_PACKED {
        return Err(PackError::Packed(largest(&entries)));
    }
    Ok(Packed {
        bytes,
        files: entries.len(),
        skipped,
    })
}

impl Entry {
    const fn size(&self) -> u64 {
        match self {
            Self::File { size } => *size,
            Self::Link { .. } => 0,
        }
    }
}

/// The largest entries at the top: at most three, and only the first when the others are small.
fn largest(entries: &[(String, Entry)]) -> Vec<(String, u64)> {
    let mut sizes = BTreeMap::<&str, u64>::new();
    for (path, entry) in entries {
        let top = path.split('/').next().unwrap_or(path);
        *sizes.entry(top).or_default() += entry.size();
    }
    let total: u64 = sizes.values().sum();
    let mut largest: Vec<(String, u64)> = sizes
        .into_iter()
        .map(|(name, size)| (name.to_owned(), size))
        .collect();
    largest.sort_by_key(|(_, size)| Reverse(*size));
    let kept = largest
        .iter()
        .take(3)
        .take_while(|(_, size)| *size >= total / 10)
        .count();
    largest.truncate(kept.max(1));
    largest
}

/// The gzip tar of `entries`, with the folders they sit in.
fn archive(root: &Path, entries: &[(String, Entry)]) -> Result<Vec<u8>, PackError> {
    let mut out = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    out.mode(tar::HeaderMode::Deterministic);
    let mut folders = BTreeSet::new();
    for (path, entry) in entries {
        for (end, _) in path.match_indices('/') {
            let folder = path.get(..end).unwrap_or_default();
            if folders.insert(folder) {
                out.append_dir(folder, root.join(folder))
                    .map_err(unreadable(folder))?;
            }
        }
        match entry {
            Entry::File { .. } => fs::File::open(root.join(path))
                .and_then(|mut file| out.append_file(path, &mut file)),
            Entry::Link { target } => {
                let mut header = tar::Header::new_gnu();
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                header.set_mode(0o777);
                header.set_uid(0);
                header.set_gid(0);
                header.set_mtime(tar::DETERMINISTIC_TIMESTAMP);
                out.append_link(&mut header, path, target)
            }
        }
        .map_err(unreadable(path))?;
    }
    out.into_inner()
        .and_then(GzEncoder::finish)
        .map_err(unreadable(""))
}

impl Walk<'_> {
    /// Adds what goes in the archive from the folder `relative`. One that the `.dockerignore`
    /// leaves `out` is searched for what a rule brings back, as far as it can be read.
    fn folder(&mut self, relative: &str, out: bool) -> Result<(), PackError> {
        let here = self.root.join(relative);
        let read: io::Result<Vec<OsString>> = fs::read_dir(&here)
            .and_then(|entries| entries.map(|entry| Ok(entry?.file_name())).collect());
        let names = match read {
            Err(_) if out => return Ok(()),
            read => read.map_err(unreadable(relative))?,
        };
        let own = ignore_file(self.root, &joined(relative, ".gitignore"));
        let text = own.as_ref().ok().and_then(Option::as_deref);
        self.git.push(GitRules {
            base: relative.to_owned(),
            list: text
                .unwrap_or_default()
                .lines()
                .filter_map(git_rule)
                .collect(),
        });
        let before = self.entries.len();
        for name in names {
            if name == ".git" {
                continue;
            }
            let path = joined(relative, &name.to_string_lossy());
            let meta = fs::symlink_metadata(here.join(&name)).map_err(unreadable(&path))?;
            if ignored_by_git(&self.git, &path, meta.is_dir()) {
                continue;
            }
            let out = decided(&self.docker, &path, meta.is_dir()).unwrap_or_default();
            if out && !meta.is_dir() && !build_reads(&path) {
                continue;
            }
            if name.to_str().is_none() {
                if out {
                    continue;
                }
                return Err(PackError::Name(path));
            }
            if meta.is_dir() {
                self.folder(&path, out)?;
            } else if meta.is_file() {
                self.entries.push((path, Entry::File { size: meta.len() }));
            } else if meta.is_symlink() {
                let target = fs::read_link(self.root.join(&path)).map_err(unreadable(&path))?;
                if stays_inside(&path, &target) {
                    self.entries.push((path, Entry::Link { target }));
                } else {
                    self.skipped += 1;
                }
            } else {
                self.skipped += 1;
            }
        }
        self.git.pop();
        // An ignore file that cannot be read matters only to a folder that something stays in.
        if self.entries.len() > before {
            own?;
        }
        Ok(())
    }
}

/// Whether the build may read the file at `path` itself, by its name: a Dockerfile, the
/// `Dockerfile.dockerignore` beside it, or the `.dockerignore` of the folder to build. Which ones
/// it reads is a setting of the service, so all of them go up.
fn build_reads(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == ".dockerignore" || name.to_ascii_lowercase().contains("dockerfile")
}

/// Whether the link at `path` with a relative `target` points inside the folder. The target
/// must not be empty, and `..` may only lead it: the kernel resolves `a/..` after it follows
/// `a`, so a `..` after a name could climb out.
fn stays_inside(path: &str, target: &Path) -> bool {
    let mut depth = Path::new(path).components().count().saturating_sub(1);
    let mut named = false;
    let mut any = false;
    for part in target.components() {
        any = true;
        match part {
            Component::Normal(_) => named = true,
            Component::CurDir => {}
            Component::ParentDir if !named => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return false,
            },
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::Read as _;

    use super::*;

    /// A case of `fixtures/source-trees.json`.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Case {
        about: String,
        files: BTreeMap<String, String>,
        #[serde(default)]
        executable: Vec<String>,
        #[serde(default)]
        links: BTreeMap<String, String>,
        archive: Vec<String>,
        /// What the browser packs when it differs; only the web interface's test reads it.
        #[serde(default, rename = "archiveOfPickedFolder")]
        _picked: Option<Vec<String>>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Cases {
        modified: u64,
        cases: Vec<Case>,
    }

    /// The entries of the archive as `ls -F` marks them: `/` for a folder, `*` for a file that
    /// can be run, and the target of a link.
    fn listed(packed: &Packed, modified: u64, files: &BTreeMap<String, String>) -> Vec<String> {
        let gz = flate2::read::GzDecoder::new(packed.bytes.as_slice());
        tar::Archive::new(gz)
            .entries()
            .unwrap()
            .map(|entry| {
                let mut entry = entry.unwrap();
                let path = entry.path().unwrap().to_str().unwrap().to_owned();
                let header = entry.header();
                assert_eq!(header.mtime().unwrap(), modified, "{path}");
                assert_eq!(header.uid().unwrap(), 0, "{path}");
                assert_eq!(header.gid().unwrap(), 0, "{path}");
                match (header.entry_type(), header.mode().unwrap()) {
                    (tar::EntryType::Directory, 0o755) => {
                        format!("{}/", path.trim_end_matches('/'))
                    }
                    (tar::EntryType::Symlink, 0o777) => {
                        let target = entry.link_name().unwrap().unwrap();
                        format!("{path} -> {}", target.to_str().unwrap())
                    }
                    (tar::EntryType::Regular, mode) => {
                        let mut text = String::new();
                        entry.read_to_string(&mut text).unwrap();
                        assert_eq!(text, files[&path], "{path}");
                        match mode {
                            0o755 => format!("{path}*"),
                            0o644 => path,
                            _ => panic!("{path}: mode {mode:o}"),
                        }
                    }
                    other => panic!("{path}: {other:?}"),
                }
            })
            .collect()
    }

    /// The web interface's `pack.test.ts` runs the same cases.
    #[cfg(unix)]
    #[test]
    fn a_source_tree_packs_as_in_the_web_interface() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let Cases { modified, cases } =
            serde_json::from_str(include_str!("../../../fixtures/source-trees.json")).unwrap();
        for case in cases {
            let files: Vec<(&str, &str)> = case
                .files
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let dir = folder(&files);
            for path in &case.executable {
                fs::set_permissions(dir.path().join(path), fs::Permissions::from_mode(0o700))
                    .unwrap();
            }
            for (path, target) in &case.links {
                symlink(target, dir.path().join(path)).unwrap();
            }
            let packed = pack(dir.path()).unwrap();
            let found = listed(&packed, modified, &case.files);
            assert_eq!(found, case.archive, "{}", case.about);
        }
    }

    fn names(packed: &Packed) -> BTreeSet<String> {
        tar::Archive::new(flate2::read::GzDecoder::new(packed.bytes.as_slice()))
            .entries()
            .unwrap()
            .map(|e| {
                let path = e.unwrap().path().unwrap().to_string_lossy().into_owned();
                path.trim_end_matches('/').to_owned()
            })
            .collect()
    }

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let full = dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_only_when_it_points_inside_the_folder() {
        let dir = folder(&[("a/real.txt", "x")]);
        std::os::unix::fs::symlink("real.txt", dir.path().join("a/inside")).unwrap();
        std::os::unix::fs::symlink("../a/real.txt", dir.path().join("a/up-and-in")).unwrap();
        std::os::unix::fs::symlink("../../etc/passwd", dir.path().join("a/out")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", dir.path().join("absolute")).unwrap();
        let packed = pack(dir.path()).unwrap();
        let found = names(&packed);
        assert!(
            found.contains("a/inside") && found.contains("a/up-and-in"),
            "{found:?}"
        );
        assert!(
            !found.contains("a/out") && !found.contains("absolute"),
            "{found:?}"
        );
        assert_eq!(packed.skipped, 2);
    }

    /// The path that stopped the packing of `dir`.
    fn stopped_at(dir: &tempfile::TempDir) -> String {
        match pack(dir.path()) {
            Err(PackError::Read(what)) => what.split(':').next().unwrap().to_owned(),
            Err(PackError::Name(path)) => path,
            other => panic!("expected an entry that cannot be packed, got {other:?}"),
        }
    }

    #[test]
    fn an_ignore_file_that_is_not_utf8_stops_the_packing() {
        for path in [".dockerignore", ".gitignore", "src/.gitignore"] {
            let dir = folder(&[("secret.txt", ""), ("src/main.rs", "")]);
            // UTF-16, as some Windows editors save it.
            fs::write(dir.path().join(path), b"\xff\xfes\0e\0c\0r\0e\0t\0").unwrap();
            assert_eq!(stopped_at(&dir), path);
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_ignore_file_that_cannot_be_read_stops_the_packing() {
        for path in [".dockerignore", ".gitignore", "src/.gitignore"] {
            let dir = folder(&[("secret.txt", ""), ("src/main.rs", "")]);
            // A link to itself refuses every user, also root, which no permission bits stop.
            let own_name = Path::new(path).file_name().unwrap();
            std::os::unix::fs::symlink(own_name, dir.path().join(path)).unwrap();
            assert_eq!(stopped_at(&dir), path);
            let missing = folder(&[("secret.txt", ""), ("src/main.rs", "")]);
            std::os::unix::fs::symlink("nowhere", missing.path().join(path)).unwrap();
            assert_eq!(stopped_at(&missing), path);
        }
    }

    #[test]
    fn an_ignore_file_in_a_folder_left_out_is_not_read() {
        let dir = folder(&[(".gitignore", "vendor/\n"), ("vendor/a", "")]);
        fs::write(dir.path().join("vendor/.gitignore"), b"\xff").unwrap();
        assert!(!names(&pack(dir.path()).unwrap()).contains("vendor"));
    }

    #[test]
    fn an_ignore_file_that_is_not_utf8_counts_only_when_something_stays_in_its_folder() {
        for (exception, stops) in [("!README.md", false), ("!data/a", true)] {
            let rules = format!("data\n{exception}\n");
            let dir = folder(&[(".dockerignore", &rules), ("data/a", ""), ("app.js", "")]);
            fs::write(dir.path().join("data/.gitignore"), b"\xff").unwrap();
            if stops {
                assert_eq!(stopped_at(&dir), "data/.gitignore");
            } else {
                assert!(!names(&pack(dir.path()).unwrap()).contains("data"));
            }
        }
    }

    // The file systems of a Mac refuse such a name.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_entry_whose_name_is_not_utf8_stops_the_packing_unless_it_is_left_out() {
        use std::os::unix::ffi::OsStrExt as _;
        let dir = folder(&[("src/main.rs", "")]);
        let name = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
        fs::write(dir.path().join("src").join(name), "").unwrap();
        assert_eq!(stopped_at(&dir), "src/caf\u{fffd}.txt");
        fs::write(dir.path().join(".gitignore"), "*.txt\n").unwrap();
        assert!(names(&pack(dir.path()).unwrap()).contains("src/main.rs"));
    }

    #[test]
    fn a_link_may_not_climb_after_a_name_or_be_empty() {
        for (path, target, inside) in [
            ("a/b", "../c", true),
            ("a/b", "./c/d", true),
            ("a/b", "c/../d", false),
            ("a/b", "link1/../../../x", false),
            ("a/b", "../../x", false),
            ("a/b", "", false),
            ("a/b", ".", true),
            ("a/b", "/etc", false),
        ] {
            assert_eq!(stays_inside(path, Path::new(target)), inside, "{target:?}");
        }
    }

    #[test]
    fn a_folder_past_the_limit_names_what_to_leave_out() {
        let dir = folder(&[("src/main.rs", "x"), ("node_modules/big.bin", "")]);
        let big = fs::File::create(dir.path().join("node_modules/big.bin")).unwrap();
        // A sparse file: nothing is written.
        big.set_len(MAX_UNPACKED + 1).unwrap();
        let error = pack(dir.path()).unwrap_err();
        assert_eq!(
            error,
            PackError::Unpacked(vec![("node_modules".to_owned(), MAX_UNPACKED + 1)])
        );
        assert!(error.to_string().contains("node_modules  1024 MiB"));
    }

    #[test]
    fn a_folder_with_no_file_to_build_is_refused() {
        let dir = folder(&[(".gitignore", "*\n"), ("src/main.rs", "")]);
        assert_eq!(pack(dir.path()).unwrap_err(), PackError::Empty);
    }
}
