// Which files of a folder go up: `.gitignore` files at any depth, as Git reads them, and a
// `.dockerignore` at the top, as Docker reads it. A path is left out when either says so. Never
// `.git`. `zeaburctl up` follows the same rules (crates/zeaburctl/src/pack.rs); the cases in
// fixtures/source-trees.json hold for both.
import ignore, { type Ignore } from "ignore"

export interface IgnoreFile {
  /** The folder it sits in, relative to the top; empty for the top. */
  folder: string
  kind: "git" | "docker"
  text: string
}

export const dirname = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")))

/** A folder, or the file that a submodule or a worktree has instead. */
const isGit = (path: string) => path.split("/").pop() === ".git"

interface DockerRule {
  pattern: RegExp
  negated: boolean
}

const literal = (text: string) => text.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&")

/** The regular expression source of a Docker pattern: `**` crosses folders anywhere. */
function dockerGlob(text: string): string {
  // Docker compares a pattern such as `**.env` with the end of the path.
  const ending = /^\*\*(?!\/)([^*?[\]\\]+)$/.exec(text)?.[1]
  if (ending !== undefined) return `.*${literal(ending)}`
  return text.replace(/\\.|\*\*\/?|\[(?:\\.|[^\\\]])+\]|./gsu, (token, at: number) => {
    switch (token[0]) {
      case "*":
        if (token === "*") return "[^/]*"
        return at + token.length === text.length ? ".*" : "(?:.*/)?"
      case "?":
        return "[^/]"
      case "[":
      case "\\":
        if (token.length === 1) throw new SyntaxError(text)
        return token[0] === "[" ? `(?!/)${token}` : literal(token.slice(1))
      default:
        return literal(token)
    }
  })
}

/** The rules of a `.dockerignore`: each also matches everything below what it names. */
function dockerRules(text: string): DockerRule[] {
  return text.split(/\r?\n/).flatMap((line) => {
    const [, not, body = ""] = /^(!?)(.*)$/s.exec(line.trim()) ?? []
    if (line.startsWith("#")) return []
    const parts: string[] = []
    for (const part of body.trim().split("/")) {
      // A pattern that starts above the folder matches nothing in it.
      if (part === ".." && parts.pop() === undefined) return []
      if (!["", ".", ".."].includes(part)) parts.push(part)
    }
    if (parts.length === 0) return []
    try {
      const glob = dockerGlob(parts.join("/").trim())
      return [{ pattern: new RegExp(`^${glob}(?:/.*)?$`, "su"), negated: not === "!" }]
    } catch {
      // Not a pattern, such as `[` alone.
      return []
    }
  })
}

/** What the build may read itself, wherever its settings say: a Dockerfile, the
 * `Dockerfile.dockerignore` beside it, or the `.dockerignore` of the folder to build. As with
 * `docker build`, a `.dockerignore` does not leave these out. */
const buildReads = (path: string) =>
  /(?:^|\/)\.dockerignore$/.test(path) || /dockerfile[^/]*$/i.test(path)

export function excluder(files: readonly IgnoreFile[]) {
  const git = new Map<string, Ignore>()
  let docker: DockerRule[] = []
  for (const file of files) {
    if (file.kind === "git") git.set(file.folder, ignore({ ignorecase: false }).add(file.text))
    else docker = dockerRules(file.text)
  }
  // An exception can bring back something below a folder.
  const exceptions = docker.some((rule) => rule.negated)
  const folders = new Map<string, boolean>()

  /** The folders from the top down to the one that holds `path`. */
  const chainOf = (path: string): string[] => {
    const parent = dirname(path)
    const parts = parent === "" ? [] : parent.split("/")
    return ["", ...parts.map((_, i) => parts.slice(0, i + 1).join("/"))]
  }

  /** Whether the `.gitignore` files above `path` leave it out; the deepest word wins. */
  const ignoredByGit = (path: string, directory: boolean): boolean => {
    const asked = directory ? `${path}/` : path
    let out = false
    for (const folder of chainOf(path)) {
      const result = git.get(folder)?.test(folder === "" ? asked : asked.slice(folder.length + 1))
      if (result?.ignored) out = true
      else if (result?.unignored) out = false
    }
    return out
  }

  const decided = (path: string, directory: boolean): boolean => {
    if (ignoredByGit(path, directory)) return true
    if (directory && exceptions) return false
    return docker.findLast((rule) => rule.pattern.test(path))?.negated === false
  }

  const folderOut = (folder: string): boolean => {
    if (folder === "") return false
    const known = folders.get(folder)
    if (known !== undefined) return known
    const out = isGit(folder) || folderOut(dirname(folder)) || decided(folder, true)
    folders.set(folder, out)
    return out
  }

  const outOfGit = (path: string, directory: boolean): boolean =>
    path !== "" && (isGit(path) || ignoredByGit(path, directory) || outOfGit(dirname(path), true))

  return {
    /** Whether the folder at `path`, or one above it, is left out. */
    folder: folderOut,
    /** Whether the file at `path` is left out. */
    file: (path: string) =>
      buildReads(path)
        ? outOfGit(path, false)
        : isGit(path) || folderOut(dirname(path)) || decided(path, false),
  }
}

/** Which ignore file `path` is, if any; a `.dockerignore` counts only at the top. */
export const ignoreKindOf = (path: string): "git" | "docker" | undefined => {
  if (path === ".dockerignore") return "docker"
  return path.split("/").pop() === ".gitignore" ? "git" : undefined
}
