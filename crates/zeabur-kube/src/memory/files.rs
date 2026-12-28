//! The files of the in-memory cluster's pods, and the commands of [`crate::files`] run on them:
//! only the argument vectors that module builds are understood; any other command is not found.

use std::collections::BTreeMap;

use futures_util::FutureExt as _;

use crate::files::{self, FilePath};
use crate::port::ExitStatus;

/// One node of a pod's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryNode {
    /// A regular file.
    File(Vec<u8>),
    /// A folder.
    Directory,
    /// A symbolic link to an absolute or relative path.
    Link(String),
}

/// A pod's files, by absolute path; `/` is always a folder. Every container of the pod sees
/// them, as it would see the pod's volumes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryFiles {
    /// The nodes, each path's parent a folder.
    pub nodes: BTreeMap<String, MemoryNode>,
    /// Paths whose writes are refused as on a read-only volume.
    pub read_only: Vec<String>,
    /// The folder commands start in; `/` when absent.
    pub working_dir: Option<String>,
    /// The owner and permission bits of a file (`"999:999 600"`), by path; `0:0 644` when absent.
    pub rights: BTreeMap<String, (String, String)>,
    /// The commands the image does not have.
    pub missing: Vec<String>,
    /// The commands that never end: a move or a copy stops with half of each file written.
    pub stalled: Vec<String>,
    /// The paths that a program writes to all the time.
    pub busy: Vec<String>,
    /// A file that a program makes while `cp` runs.
    pub made_during_copy: Option<(String, Vec<u8>)>,
}

const MODIFIED: i64 = 1_760_000_000;

/// Whether `path` is inside `folder`, which is empty for `/`.
fn below(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

impl MemoryFiles {
    /// Adds a file, and the folders above it.
    pub fn file(&mut self, path: &str, contents: impl Into<Vec<u8>>) -> &mut Self {
        self.parents(path);
        self.nodes
            .insert(path.to_owned(), MemoryNode::File(contents.into()));
        self
    }

    /// Adds a folder, and the folders above it.
    pub fn directory(&mut self, path: &str) -> &mut Self {
        self.parents(path);
        self.nodes.insert(path.to_owned(), MemoryNode::Directory);
        self
    }

    /// Adds a link to `target`, and the folders above it.
    pub fn link(&mut self, path: &str, target: &str) -> &mut Self {
        self.parents(path);
        self.nodes
            .insert(path.to_owned(), MemoryNode::Link(target.to_owned()));
        self
    }

    fn parents(&mut self, path: &str) {
        let mut at = FilePath::parse(path).and_then(|p| p.parent());
        while let Some(folder) = at {
            if !folder.is_root() {
                self.nodes
                    .entry(folder.as_str().to_owned())
                    .or_insert(MemoryNode::Directory);
            }
            at = folder.parent();
        }
    }

    fn node(&self, path: &str) -> Option<&MemoryNode> {
        if path == "/" {
            Some(&MemoryNode::Directory)
        } else {
            self.nodes.get(path)
        }
    }

    /// `path` with every link resolved.
    fn resolve(&self, path: &str) -> Option<String> {
        let mut done = String::new();
        let mut parts: Vec<String> = path
            .split('/')
            .filter(|p| !p.is_empty())
            .rev()
            .map(str::to_owned)
            .collect();
        let mut hops = 0;
        while let Some(part) = parts.pop() {
            match part.as_str() {
                "." => continue,
                ".." => {
                    let cut = done.rfind('/').unwrap_or(0);
                    done.truncate(cut);
                    continue;
                }
                _ => {}
            }
            let next = format!("{done}/{part}");
            match self.node(&next)? {
                MemoryNode::Link(target) => {
                    hops += 1;
                    if hops > 40 {
                        return None;
                    }
                    if target.starts_with('/') {
                        done.clear();
                    }
                    parts.extend(
                        target
                            .split('/')
                            .filter(|p| !p.is_empty())
                            .rev()
                            .map(str::to_owned),
                    );
                }
                MemoryNode::File(_) | MemoryNode::Directory => done = next,
            }
        }
        Some(if done.is_empty() {
            "/".to_owned()
        } else {
            done
        })
    }

    /// `path` with the links in the folder it is in resolved, but not its own; `None` when that
    /// folder does not exist.
    fn entry(&self, path: &str) -> Option<String> {
        let path = FilePath::parse(path)?;
        let (Some(folder), Some(name)) = (path.parent(), path.name()) else {
            return Some(path.as_str().to_owned());
        };
        let folder = FilePath::parse(&self.resolve(folder.as_str())?)?;
        Some(folder.join(name)?.as_str().to_owned())
    }

    fn stat(&self, path: &str, follow: bool) -> Option<(u32, usize)> {
        let path = if follow {
            self.resolve(path)?
        } else {
            self.entry(path)?
        };
        Some(match self.node(&path)? {
            MemoryNode::File(data) => (0o100_644, data.len()),
            MemoryNode::Directory => (0o040_755, 4096),
            MemoryNode::Link(target) => (0o120_777, target.len()),
        })
    }

    fn children(&self, folder: &str) -> Vec<String> {
        let prefix = if folder == "/" {
            "/".to_owned()
        } else {
            format!("{folder}/")
        };
        self.nodes
            .keys()
            .filter_map(|path| path.strip_prefix(&prefix))
            .filter(|rest| !rest.is_empty() && !rest.contains('/'))
            .map(str::to_owned)
            .collect()
    }

    fn rights_of(&self, path: &str) -> (String, String) {
        self.rights
            .get(path)
            .cloned()
            .unwrap_or_else(|| ("0:0".to_owned(), "644".to_owned()))
    }

    fn writable(&self, path: &str) -> bool {
        !self.read_only.iter().any(|ro| {
            FilePath::parse(path)
                .zip(FilePath::parse(ro))
                .is_some_and(|(p, ro)| p.is_within(&ro))
        })
    }

    /// Whether `command` never ends.
    pub(crate) fn stalls(&self, command: &[String]) -> bool {
        command.first().is_some_and(|p| self.stalled.contains(p))
    }

    /// Runs `command` with `input` on standard input: its exit, standard output and error.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per command the files module builds, read side by side"
    )]
    pub(crate) fn run(
        &mut self,
        command: &[String],
        input: &[u8],
    ) -> (ExitStatus, Vec<u8>, Vec<u8>) {
        let args: Vec<&str> = command.iter().map(String::as_str).collect();
        let fail = |message: String| (ExitStatus::Exited(1), Vec::new(), message.into_bytes());
        let ok = |out: Vec<u8>| (ExitStatus::Exited(0), out, Vec::new());
        let has = |program: &str| !self.missing.iter().any(|m| m == program);
        if !args.first().is_some_and(|program| has(program)) {
            return (ExitStatus::CommandNotFound, Vec::new(), Vec::new());
        }
        match args.as_slice() {
            ["tar", "--help"] => ok(b"Usage: tar\n".to_vec()),
            ["find", start, "-mindepth", "1", "-maxdepth", "1", "-print0"] => {
                let Some(folder) = start.strip_suffix("/.") else {
                    return fail(format!("find: {start}: unexpected"));
                };
                let folder = if folder.is_empty() { "/" } else { folder };
                match self.resolve(folder) {
                    Some(real) if self.node(&real) == Some(&MemoryNode::Directory) => {
                        let mut out = Vec::new();
                        for name in self.children(&real) {
                            out.extend_from_slice(format!("{start}/{name}\0").as_bytes());
                        }
                        ok(out)
                    }
                    Some(_) => fail(format!("find: '{start}': Not a directory")),
                    None => fail(format!("find: '{start}': No such file or directory")),
                }
            }
            [
                "find",
                paths @ ..,
                "-maxdepth",
                "0",
                "-print0",
                "-exec",
                "readlink",
                "-f",
                "--",
                "{}",
                ";",
            ] => {
                let mut out = String::new();
                for path in paths {
                    if self.stat(path, false).is_none() {
                        continue;
                    }
                    out.push_str(path);
                    out.push('\0');
                    if let Some(real) = self.resolve(path).filter(|_| has("readlink")) {
                        out.push_str(&real);
                        out.push('\n');
                    }
                }
                ok(out.into_bytes())
            }
            [
                "find",
                start,
                "-mindepth",
                "1",
                rest @ ..,
                "-iname",
                pattern,
                "-print0",
            ] => {
                let folder = start.strip_suffix("/.").unwrap_or(start);
                let pruned: Vec<&str> = rest.iter().filter_map(|a| a.strip_prefix("/.")).collect();
                let text = pattern.trim_matches('*').replace('\\', "").to_lowercase();
                let found: Vec<u8> = self
                    .nodes
                    .keys()
                    .filter(|path| below(path, folder))
                    .filter(|path| !pruned.iter().any(|p| path == p || below(path, p)))
                    .filter(|path| {
                        let name = path.rsplit('/').next().unwrap_or_default();
                        name.to_lowercase().contains(&text)
                    })
                    .filter_map(|path| path.strip_prefix(folder))
                    .flat_map(|rest| format!("{start}{rest}\0").into_bytes())
                    .collect();
                ok(found)
            }
            [
                "find",
                path,
                "-type",
                "f",
                "-exec",
                "stat",
                "-c",
                "%s",
                "--",
                "{}",
                "+",
            ] => {
                let sizes: String = self
                    .nodes
                    .iter()
                    .filter(|(at, _)| at == path || below(at, path))
                    .filter_map(|(_, node)| match node {
                        MemoryNode::File(data) => Some(format!("{}\n", data.len())),
                        MemoryNode::Directory | MemoryNode::Link(_) => None,
                    })
                    .collect();
                ok(sizes.into_bytes())
            }
            ["stat", "-c", "%u:%g %a", "--", path] => {
                if self.node(path).is_none() {
                    return fail(format!(
                        "stat: can't stat '{path}': No such file or directory"
                    ));
                }
                let (owner, mode) = self.rights_of(path);
                ok(format!("{owner} {mode}\n").into_bytes())
            }
            ["stat", rest @ ..] => {
                let (follow, rest) = match rest {
                    ["-L", rest @ ..] => (true, rest),
                    _ => (false, rest),
                };
                let ["-c", "%f %s %Y %n", "--", paths @ ..] = rest else {
                    return fail("stat: unexpected".to_owned());
                };
                let mut out = Vec::new();
                let mut err = Vec::new();
                for path in paths {
                    match self.stat(path, follow) {
                        Some((mode, size)) => out.extend_from_slice(
                            format!("{mode:x} {size} {MODIFIED} {path}\n").as_bytes(),
                        ),
                        None => err.extend_from_slice(
                            format!("stat: can't stat '{path}': No such file or directory\n")
                                .as_bytes(),
                        ),
                    }
                }
                let code = i32::from(!err.is_empty());
                (ExitStatus::Exited(code), out, err)
            }
            ["readlink", "-f", "--", "."] => {
                ok(format!("{}\n", self.working_dir.as_deref().unwrap_or("/")).into_bytes())
            }
            ["readlink", "-f", "--", path] => self.resolve(path).map_or_else(
                || (ExitStatus::Exited(1), Vec::new(), Vec::new()),
                |real| ok(format!("{real}\n").into_bytes()),
            ),
            ["tar", "-c", "-f", "-", "-C", parent, member] => {
                let Some(name) = member.strip_prefix("./") else {
                    return fail("tar: unexpected".to_owned());
                };
                let path = if *parent == "/" {
                    format!("/{name}")
                } else {
                    format!("{parent}/{name}")
                };
                let (flag, data) = match self.node(&path) {
                    Some(MemoryNode::File(data)) => (tar::EntryType::Regular, data.clone()),
                    Some(MemoryNode::Directory) => (tar::EntryType::Directory, Vec::new()),
                    Some(MemoryNode::Link(_)) => (tar::EntryType::Symlink, Vec::new()),
                    None => {
                        return fail(format!("tar: {member}: No such file or directory"));
                    }
                };
                let size = data.len() as u64;
                let mut out = files::entry_header(member, flag, size, 0, 0o644);
                out.extend_from_slice(&data);
                for (at, node) in &self.nodes {
                    let (Some(rest), MemoryNode::File(data)) = (at.strip_prefix(&path), node)
                    else {
                        continue;
                    };
                    if !rest.starts_with('/') {
                        continue;
                    }
                    let size = data.len() as u64;
                    let name = format!("{member}{rest}");
                    out.extend(files::file_header(&name, size, 0, 0o644));
                    out.extend_from_slice(data);
                    out.resize(out.len().next_multiple_of(512), 0);
                }
                out.extend(files::archive_end(size));
                ok(out)
            }
            ["tar", "-x", "-m", "-o", "-f", "-", "-C", folder] => {
                let real = self.resolve(folder);
                let Some(real) = real.filter(|r| self.node(r) == Some(&MemoryNode::Directory))
                else {
                    return fail(format!(
                        "tar: can't change directory to '{folder}': No such file or directory"
                    ));
                };
                if !self.writable(&real) {
                    return fail(format!("tar: {folder}: Read-only file system"));
                }
                match files::read_archive(&mut &*input).now_or_never() {
                    Some(Ok((name, data, mode))) => {
                        let path = if real == "/" {
                            format!("/{name}")
                        } else {
                            format!("{real}/{name}")
                        };
                        if self.node(&path) == Some(&MemoryNode::Directory) {
                            return fail(format!("tar: can't open '{name}': Is a directory"));
                        }
                        self.rights
                            .insert(path.clone(), ("0:0".to_owned(), format!("{mode:o}")));
                        self.nodes.insert(path, MemoryNode::File(data));
                        ok(Vec::new())
                    }
                    Some(Err(e)) => fail(format!("tar: {e}")),
                    None => fail("tar: the archive is not all there".to_owned()),
                }
            }
            ["mkdir", "--", path] | ["mkdir", "-m", "700", "--", path] => {
                let cannot = format!("mkdir: can't create directory '{path}'");
                match self.entry(path) {
                    None => fail(format!("{cannot}: No such file or directory")),
                    Some(real) if !self.writable(&real) => {
                        fail(format!("{cannot}: Read-only file system"))
                    }
                    Some(real) if self.node(&real).is_some() => {
                        fail(format!("{cannot}: File exists"))
                    }
                    Some(real) => {
                        self.nodes.insert(real, MemoryNode::Directory);
                        ok(Vec::new())
                    }
                }
            }
            [
                "find",
                path,
                "-exec",
                "stat",
                "-c",
                "%i %s %y",
                "--",
                "{}",
                "+",
            ] => {
                let inside = self.nodes.iter();
                let inside = inside.filter(|(at, _)| at == path || below(at, path));
                let out: Vec<String> = inside.map(|(at, node)| format!("{at} {node:?}")).collect();
                for busy in self.busy.clone() {
                    if let Some(MemoryNode::File(data)) = self.nodes.get_mut(&busy) {
                        data.push(b'+');
                    }
                }
                ok(out.join("\n").into_bytes())
            }
            ["chown", owner, "--", path] => {
                let (_, mode) = self.rights_of(path);
                self.rights
                    .insert((*path).to_owned(), ((*owner).to_owned(), mode));
                ok(Vec::new())
            }
            ["chmod", mode, "--", path] => {
                let (owner, _) = self.rights_of(path);
                self.rights
                    .insert((*path).to_owned(), (owner, (*mode).to_owned()));
                ok(Vec::new())
            }
            ["mv", "-f", "--", from, to] => {
                if !self.writable(from) || !self.writable(to) {
                    return fail(format!("mv: '{to}': Read-only file system"));
                }
                let Some(node) = self.nodes.remove(*from) else {
                    return fail(format!(
                        "mv: can't rename '{from}': No such file or directory"
                    ));
                };
                let rights = self.rights_of(from);
                self.rights.remove(*from);
                self.rights.insert((*to).to_owned(), rights);
                self.nodes.insert((*to).to_owned(), node);
                ok(Vec::new())
            }
            [program @ "mv", "-n", "--", from, to] | [program @ "cp", "-a", "--", from, to] => {
                let moves = *program == "mv";
                let into = to.strip_suffix('/').map(|folder| {
                    let name = from.rsplit('/').next().unwrap_or_default();
                    format!("{folder}/{name}")
                });
                let to = into.as_deref().unwrap_or(to);
                if moves && self.node(to).is_some() {
                    return ok(Vec::new());
                }
                if (moves && !self.writable(from)) || !self.writable(to) {
                    return fail(format!("{program}: '{to}': Read-only file system"));
                }
                let taken: Vec<(String, MemoryNode)> = self
                    .nodes
                    .iter()
                    .filter(|(path, _)| path == from || below(path, from))
                    .map(|(p, n)| (p.clone(), n.clone()))
                    .collect();
                if taken.is_empty() {
                    return fail(format!("{program}: '{from}': No such file or directory"));
                }
                if !moves && let Some((path, data)) = self.made_during_copy.clone() {
                    self.nodes.insert(path, MemoryNode::File(data));
                }
                let stalled = self.stalls(command);
                for (path, mut node) in taken {
                    if stalled {
                        if let MemoryNode::File(contents) = &mut node {
                            contents.truncate(contents.len() / 2);
                        }
                    } else if moves {
                        self.nodes.remove(&path);
                    }
                    let rest = path.strip_prefix(*from).unwrap_or_default();
                    self.nodes.insert(format!("{to}{rest}"), node);
                }
                ok(Vec::new())
            }
            ["rm", "-r", "-f", "--", path] => {
                let Some(real) = self.entry(path) else {
                    return ok(Vec::new());
                };
                if !self.writable(&real) {
                    return fail(format!("rm: can't remove '{path}': Read-only file system"));
                }
                self.nodes.retain(|p, _| *p != real && !below(p, &real));
                ok(Vec::new())
            }
            _ => (ExitStatus::CommandNotFound, Vec::new(), Vec::new()),
        }
    }
}
