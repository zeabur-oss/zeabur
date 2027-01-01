// A service from a Git repository: the form, sent as one `createBuiltService` change. The server
// makes Zeabur Builder's Build and the objects of the service that runs what it builds.
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import type { Build } from "@/model/builds"
import { textProblem } from "@/model/rules"
import {
  hostProblem,
  servedPortProblem,
  serviceNameProblem,
  type ImageService,
} from "@/model/image-service"
import type { Profile } from "@/model/pod-security"
import { startField, startInvalid, startText } from "@/model/start-command"
import { isNotInstalled } from "@/lib/status"

type Change = Schemas.Change

export type BuildMethod = Schemas.BuildMethod
export const buildMethods: BuildMethod[] = ["railpack", "dockerfile", "agent"]

/** `githubApp`: the cluster's GitHub App, through an installation granted to the project. */
export type Access = "public" | "deployKey" | "token" | "githubApp"

export interface GitService extends Pick<
  ImageService,
  "name" | "port" | "publicUrl" | "host" | "security" | "start"
> {
  variables: Schemas.NameValue[]
  url: string
  /** Empty: the repository's default branch. */
  branch: string
  /** Empty: the repository's root. */
  directory: string
  method: BuildMethod
  /** For `dockerfile`, relative to `directory`. Empty: `Dockerfile`. */
  dockerfile: string
  /** Passed to the build as BuildKit secrets, from the Secret `<name>-build-env`. */
  buildVariables: { name: string; value: string }[]
  /** For `railpack`, the folder a static website is served from, relative to `directory`. Left out
   * until the person types one; `buildVariables` can hold it. */
  outputDir?: string
  access: Access
  /** For `token`. */
  username: string
  token: string
  /** For `deployKey` on a host Zeabur does not pin: its `known_hosts` lines. */
  knownHosts: string
  /** For `githubApp`. */
  installationId?: number
}

/** What Railpack's apps listen on once Zeabur sets `PORT`; the form starts with it. */
export const DEFAULT_BUILT_PORT = "8080"

/** The method the form builds with: the person's once they choose, else Dockerfile when the
 * folder has one at the path. */
export const derivedMethod = (chosen: boolean, method: BuildMethod, dockerfileFound: boolean) =>
  chosen ? method : dockerfileFound ? "dockerfile" : "railpack"

/** The port a service listens on before the person types one: Railpack's, and none for a
 * Dockerfile (no network). */
export const defaultPort = (method: BuildMethod) =>
  method === "railpack" ? DEFAULT_BUILT_PORT : ""

/** Where the Dockerfile is in the repository or folder: `dockerfile` is relative to `directory`. */
export const dockerfileAt = (directory: string, dockerfile: string) =>
  [cleanPath(directory), cleanPath(dockerfile) || "Dockerfile"].filter(Boolean).join("/")

export const newGitService = (): GitService => ({
  url: "",
  branch: "",
  directory: "",
  method: "railpack",
  dockerfile: "",
  buildVariables: [],
  access: "public",
  username: "",
  token: "",
  knownHosts: "",
  name: "",
  port: DEFAULT_BUILT_PORT,
  publicUrl: true,
  host: "",
  variables: [],
  security: "restricted",
  start: startText(undefined),
})

/** The profile a build's image suits: Railpack's images run as user 1000, and a Dockerfile's as
 * it says, often root. The agent builds the folder's own Dockerfile when it has one; otherwise it
 * writes one whose image runs as a numeric user other than root, as Zeabur Builder checks. When the
 * form cannot see the files, as for a Git repository, the agent keeps the Dockerfile profile. */
export const buildProfile = (method: BuildMethod, folderDockerfile: boolean | undefined): Profile =>
  method === "railpack" || (method === "agent" && folderDockerfile === false)
    ? "restricted"
    : "baseline"

const BRANCH = new RegExp(rules["BuildSource.git.branch"].pattern)

/** What is wrong with the address: nothing typed, a read of it not answered yet, an address the
 * server's read refused, or a read that failed otherwise. Review waits for the read, since the
 * access the form sends depends on it. */
export type UrlProblem = "empty" | "pending" | "invalid" | "unread" | undefined

/** Whether `url` holds a user name or password besides the plain user of an SSH address. */
export function namesLogin(url: string): boolean {
  const [, scheme = "", user] = /^\s*(?:([^:/@]+):\/\/)?(.*)@/s.exec(url) ?? []
  return user !== undefined && (/^https?$/i.test(scheme) || user.includes(":"))
}

export function urlProblem(
  url: string,
  read: { current: boolean; answered: boolean; refused: boolean; failed: boolean },
): UrlProblem {
  if (url.trim() === "") return "empty"
  if (namesLogin(url)) return "invalid"
  if (!read.current) return "pending"
  if (read.refused) return "invalid"
  if (read.failed) return "unread"
  return read.answered ? undefined : "pending"
}

export function branchProblem(branch: string): "invalid" | undefined {
  const value = branch.trim()
  if (value === "") return undefined
  return BRANCH.test(value) ? undefined : "invalid"
}

/** A path inside the repository as the Build takes it: no `./` in front, no `/` behind. */
const cleanPath = (path: string) =>
  path
    .trim()
    .replace(/^\.?\/+/, "")
    .replace(/\/+$/, "")

/** What is wrong with a directory or Dockerfile path, by the server's rule; empty is fine. */
export function pathProblem(path: string): "long" | "invalid" | undefined {
  return textProblem(cleanPath(path), rules["BuildOptionsChange.contextDir"])
}

/** Railpack's variables for the folder it serves as a static website: for a project with a
 * `package.json`, and for one without. Each is read by one kind only, so both are set. */
const OUTPUT_DIR = ["RAILPACK_SPA_OUTPUT_DIR", "RAILPACK_STATIC_FILE_ROOT"]

const isOutputDir = ({ name }: { name: string }) => OUTPUT_DIR.includes(name)

/** The output folder that build variables hold. */
export const outputDirIn = (variables: readonly Schemas.NameValue[]) =>
  OUTPUT_DIR.map((name) => variables.findLast((v) => v.name === name)?.value).find(Boolean)

/** An output folder as Railpack takes it. `.` is the root directory itself; empty is not set. */
const cleanOutputDir = (dir: string) => (/^\.\/*$/.test(dir.trim()) ? "." : cleanPath(dir))

/** The build variables with `dir` as the output folder; empty removes it, and without `dir` they
 * stay as they are. */
export function withOutputDir(
  variables: Schemas.NameValue[],
  dir: string | undefined,
): Schemas.NameValue[] {
  if (dir === undefined) return variables
  const value = cleanOutputDir(dir)
  return [
    ...variables.filter((v) => !isOutputDir(v)),
    ...(value ? OUTPUT_DIR.map((name) => ({ name, value })) : []),
  ]
}

/** What is wrong with the output folder typed in its field: a path as the other ones, whose folders
 * may also start with a dot, such as `.vitepress/dist`. One set by hand as a build variable is not
 * checked. */
export function outputDirProblem(typed: string | undefined) {
  const path = cleanOutputDir(typed ?? "")
  return path === "." ? undefined : pathProblem(path.replace(/(^|\/)\.(?=[^./])/g, "$1"))
}

/** What is wrong with the fields every service built by Zeabur Builder has. */
export function builtProblems(
  form: BuiltService,
  {
    taken,
    badEnv,
    badBuildEnv,
  }: { taken: readonly string[]; badEnv: boolean; badBuildEnv: boolean },
) {
  return {
    name: serviceNameProblem(form.name, taken),
    port: servedPortProblem(form.port, form.publicUrl, form.variables),
    host: form.publicUrl ? hostProblem(form.host) : undefined,
    directory: pathProblem(form.directory),
    dockerfile: pathProblem(form.dockerfile),
    outputDir: form.method === "railpack" ? outputDirProblem(form.outputDir) : undefined,
    env: badEnv,
    buildEnv: badBuildEnv,
    start: startInvalid(form.start),
  }
}

/** What is wrong with how the form reads the repository, its access and user resolved. */
export function repositoryProblems(
  form: GitSource,
  { url, hostChecked }: { url: UrlProblem; hostChecked: boolean },
) {
  return {
    url,
    branch: branchProblem(form.branch),
    hostKeys: form.access === "deployKey" && !hostChecked,
    token: form.access === "token" && (form.token.trim() === "" || form.username.trim() === ""),
    installation: form.access === "githubApp" && !form.installationId,
  }
}

/** What a service built by Zeabur Builder needs from its form, whatever the source. */
export type BuiltService = Pick<
  GitService,
  | "name"
  | "port"
  | "publicUrl"
  | "host"
  | "variables"
  | "security"
  | "start"
  | "method"
  | "buildVariables"
  | "outputDir"
  | "directory"
  | "dockerfile"
>

/** The repository a Build reads and how it builds it: what a new Git service and a Git source
 * share. */
export type GitSource = Pick<
  GitService,
  | "url"
  | "branch"
  | "directory"
  | "method"
  | "dockerfile"
  | "access"
  | "username"
  | "token"
  | "knownHosts"
  | "installationId"
>

/** How Zeabur Builder reads the repository, as the form chose. */
function accessOf(form: GitSource): Schemas.GitAccess {
  const knownHosts = form.knownHosts.trim()
  switch (form.access) {
    case "public":
      return { type: "public" }
    case "token":
      return { type: "token", username: form.username.trim(), token: form.token.trim() }
    case "deployKey":
      // A host Zeabur pins takes its pinned keys whatever the form holds.
      return knownHosts ? { type: "deployKey", knownHosts: form.knownHosts } : { type: "deployKey" }
    case "githubApp":
      return { type: "githubApp", installationId: form.installationId ?? 0 }
  }
}

/** The paths of a Build as the form gives them: the Dockerfile only for `dockerfile`. */
export function buildPaths(form: Pick<BuiltService, "method" | "directory" | "dockerfile">) {
  const directory = cleanPath(form.directory)
  const dockerfile = form.method === "dockerfile" ? cleanPath(form.dockerfile) : ""
  return {
    method: form.method,
    ...(directory ? { directory } : {}),
    ...(dockerfile ? { dockerfile } : {}),
  }
}

/** The branch and folder the build reads, left out for the repository's own. */
export function sourceFolder(form: Pick<GitSource, "branch" | "directory">) {
  const branch = form.branch.trim()
  const directory = cleanPath(form.directory)
  return { ...(branch ? { branch } : {}), ...(directory ? { directory } : {}) }
}

/** The Build the form asks for, reading the repository. */
function gitBuild(form: GitSource): Schemas.BuildInput {
  const branch = form.branch.trim()
  return {
    source: {
      type: "git",
      url: form.url.trim(),
      ...(branch ? { branch } : {}),
      access: accessOf(form),
    },
    ...buildPaths(form),
  }
}

/** The service fields of a new built service, with its `build`. */
export function builtServiceChange(
  form: BuiltService,
  build: Schemas.BuildInput,
): Schemas.BuiltServiceChange {
  const port = form.port.trim()
  return {
    name: form.name,
    ...(port ? { port: Number(port) } : {}),
    ...(port && form.publicUrl ? { host: form.host.trim() } : {}),
    variables: form.variables,
    security: form.security,
    ...startField(form.start),
    build: { ...build, buildVariables: form.buildVariables },
  }
}

/** The change the form sends. */
export const gitChange = (form: GitService): Schemas.BuiltServiceChange =>
  builtServiceChange(form, gitBuild(form))

export const createGitService = (form: GitService): Change[] => [
  { op: "createBuiltService", ...gitChange(form) },
]

export const newGitSource = (method: BuildMethod = "railpack"): GitSource => ({
  url: "",
  branch: "",
  directory: "",
  method,
  dockerfile: "",
  access: "public",
  username: "",
  token: "",
  knownHosts: "",
})

/** How a Build builds, by its builder. */
export const methodOf = (build: Build): BuildMethod =>
  build.builder === "dockerfile" || build.builder === "agent" ? build.builder : "railpack"

/** The branch a Build follows as the form takes it: empty for the repository's default. */
const branchField = (ref: string | null | undefined) =>
  !ref || ref === "HEAD" ? "" : ref.replace(/^refs\/(heads|tags)\//, "")

export function gitInstallation(current: GitSource | undefined, url: string, listed?: number) {
  return current?.access === "githubApp" && url === current.url ? current.installationId : listed
}

/** The form for a Build as it is: its repository, branch, paths and method. Credentials stay in
 * their Secret: an SSH address reads with its deploy key, credentials over HTTPS with a token typed
 * again; a repository the GitHub App reads resolves to the App as in "Deploy from Git". */
export function gitSourceOf(build: Build | undefined): GitSource {
  if (!build) return newGitSource()
  const url = build.gitUrl ?? ""
  const access: Access = build.access ?? "public"
  return {
    ...newGitSource(methodOf(build)),
    url,
    branch: branchField(build.gitRef),
    directory: build.contextDir ?? "",
    dockerfile: build.dockerfile ?? "",
    access,
    installationId: build.installationId ?? undefined,
  }
}

/** The form with the Build's paths as they are now: its options form edits them, and a change of
 * source keeps them. */
export const withPathsOf = (form: GitSource, build: Build | undefined): GitSource =>
  build ? { ...form, directory: build.contextDir ?? "", dockerfile: build.dockerfile ?? "" } : form

/** The change that builds `container` of `workload` from the repository: a new Build named after
 * the workload, or its Build reading the repository instead. */
export const gitSourceChange = (
  form: GitSource,
  workload: Schemas.WorkloadRef,
  container?: string,
): Change => ({
  op: "setBuild",
  workload,
  ...(container ? { container } : {}),
  build: gitBuild(form),
})

/** A Build's options as the service's settings edit them. */
export interface BuildOptions {
  directory: string
  dockerfile: string
  /** The output folder the Build has and the one typed; without `now` it stays. */
  outputDir?: { was?: string; now?: string }
  /** Variables to remove, by name. */
  removed: string[]
  /** Variables to add, or whose values to replace. */
  set: { name: string; value: string }[]
}

export const buildOptionsOf = (build: Build): BuildOptions => ({
  directory: build.contextDir ?? "",
  dockerfile: build.dockerfile ?? "",
  removed: [],
  set: [],
})

/** The build variables apart from the output folder, which has its own field. */
export const otherVariables = (build: Build) =>
  methodOf(build) === "railpack" ? build.env.filter((v) => !isOutputDir(v)) : build.env

/** Where the Secret with the output folder of `build` is, when the Build does not hold it itself. */
export function outputDirSecret(build: Build): { secret: string; key: string } | undefined {
  if (build.outputDir || methodOf(build) !== "railpack") return undefined
  const found = OUTPUT_DIR.map((name) => build.env.find((v) => v.name === name)).find(Boolean)
  return found?.secretName && found.key ? { secret: found.secretName, key: found.key } : undefined
}

/** The change that gives `build` the options of the form; none when it has them already. */
export function buildOptionsChange(
  build: Build,
  { directory, dockerfile, outputDir, ...typed }: BuildOptions,
): Extract<Change, { op: "buildOptions" }> | undefined {
  const paths = { contextDir: cleanPath(directory), dockerfile: cleanPath(dockerfile) }
  let { removed, set } = typed
  if (outputDir?.now !== undefined) {
    const same = cleanOutputDir(outputDir.now) === cleanOutputDir(outputDir.was ?? "")
    const had = same ? [] : build.env.filter(isOutputDir).map((v) => v.name)
    removed = [...removed.filter((name) => !OUTPUT_DIR.includes(name)), ...had]
    set = withOutputDir(set, same ? "" : outputDir.now)
  }
  const env: Schemas.EnvEditSecretValueFrom[] = [
    ...removed
      .filter((name) => !set.some((v) => v.name === name))
      .map((name) => ({ op: "remove" as const, name })),
    ...set.map((v) => ({ op: "set" as const, ...v })),
  ]
  const same =
    paths.contextDir === (build.contextDir ?? "") && paths.dockerfile === (build.dockerfile ?? "")
  return same && env.length === 0
    ? undefined
    : { op: "buildOptions", build: build.name, ...paths, env }
}

/** What "Deploy from Git" lacks in this cluster: components to install, whether Keel is missing
 * with nothing that installs it here, and whether Zeabur's chart names no registry. Unknown counts
 * as there. */
export interface GitNeeds {
  install: Schemas.ComponentRef[]
  keelUnavailable: boolean
  registrySetting: boolean
}

export function gitNeeds({
  builds,
  capabilities,
  registry,
}: {
  builds: Pick<Schemas.ProjectBuilds, "error" | "component"> | undefined
  capabilities: Schemas.Capability[] | undefined
  /** `""` when Zeabur has no registry setting; `undefined` while unknown. */
  registry: string | undefined
}): GitNeeds | undefined {
  const install: Schemas.ComponentRef[] = []
  if (builds && isNotInstalled(builds.error) && builds.component) install.push(builds.component)
  const keel = missingKeel(capabilities)
  if (keel?.install) install.push(keel.install)
  const keelUnavailable = keel !== undefined && !keel.install
  const registrySetting = registry === ""
  return install.length > 0 || keelUnavailable || registrySetting
    ? { install, keelUnavailable, registrySetting }
    : undefined
}

/** Image updates (Keel) when the cluster has none, with the component that installs it here if
 * any; `undefined` when it is there or unknown. */
export const missingKeel = (capabilities: Schemas.Capability[] | undefined) => {
  const keel = capabilities?.find((c) => c.name === "image-updates")
  return keel?.existing === false ? { install: keel.install ?? undefined } : undefined
}
