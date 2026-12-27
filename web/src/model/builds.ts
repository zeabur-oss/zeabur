import type { Schemas } from "@/api/client"
import { isNotInstalled, unreadError } from "@/lib/status"
import type { Service } from "@/model/service"

export type Build = Schemas.ProjectBuild
export type BuildRun = Schemas.ProjectBuildRun
export type BuildStep = Schemas.BuildStep
export type BuildPhase = Schemas.BuildPhase
export type PhaseState = Schemas.PhaseState

/** The registry and repository, without the tag or digest. */
export function registryPath(image: string) {
  let name = image.trim()
  const at = name.indexOf("@")
  if (at >= 0) name = name.slice(0, at)
  const slash = name.lastIndexOf("/")
  const colon = name.lastIndexOf(":")
  if (colon > slash) name = name.slice(0, colon)
  const [first = "", ...rest] = name.split("/")
  const host = first.toLowerCase()
  if (rest.length && (host.includes(".") || host.includes(":") || host === "localhost")) {
    return { registry: host === "index.docker.io" ? "docker.io" : host, path: rest.join("/") }
  }
  return { registry: "docker.io", path: name }
}

export const digestOf = (image: string) => image.match(/@(sha256:[0-9a-f]{64})$/)?.[1]
export const tagOf = (image: string) => {
  const name = image.split("@")[0] ?? image
  const slash = name.lastIndexOf("/")
  const colon = name.lastIndexOf(":")
  return colon > slash ? name.slice(colon + 1) : undefined
}

/** A container and the Build whose repository its image is in. */
export interface Built {
  container: string
  init?: boolean
  image: string
  build: Build
}

/** The server resolves each container, including init containers. */
export function builtContainers(service: Service, builds: readonly Build[]): Built[] {
  const out: Built[] = []
  for (const container of service.containers) {
    if (!container.image) continue
    const name = service.buildSources?.[container.name]?.build
    const build = builds.find((b) => b.name === name)
    if (build)
      out.push({ container: container.name, init: container.init, image: container.image, build })
  }
  return out
}

/** Only the server decides which Builds can be chosen. */
export function buildChoices(service: Service) {
  return service.containers.flatMap(({ name }) => {
    const source = service.buildSources?.[name]
    return source && source.candidates.length > 1 ? [{ container: name, ...source }] : []
  })
}

/** Whether a Build makes one of the service's images, known or still to choose. */
export const isBuilt = (service: Service, builds: readonly Build[]) =>
  builds.length > 0 || buildChoices(service).length > 0

export type BuildChoice = ReturnType<typeof buildChoices>[number]

/** The regular container a source change builds for: the one that runs the Build's image, or the
 * first when there is no Build yet. None when only init containers run the Build's image. */
export function sourceContainer(service: Service, build: Build | undefined): string | undefined {
  const main = service.containers.filter((c) => !c.init)
  if (!build) return main[0]?.name
  const built = builtContainers(service, [build]).map((b) => b.container)
  return main.find((c) => built.includes(c.name))?.name
}

/** The Builds that make any of the service's images, each once. */
export function buildsOf(service: Service, builds: readonly Build[] | undefined): Build[] {
  const found = builtContainers(service, builds ?? []).map((b) => b.build)
  return found.filter((b, i) => found.findIndex((other) => other.name === b.name) === i)
}

/** Whether `image` is the Build's newest: the same digest, or the same tag when it has none. */
export function runsLatest(image: string, build: Build): boolean | undefined {
  const latest = build.latestImage
  if (!latest) return undefined
  const have = digestOf(image)
  const want = digestOf(latest)
  if (have && want) return have === want
  return tagOf(image) !== undefined && tagOf(image) === tagOf(latest)
}

/** The Build's runs, newest first. */
export const runsOf = (runs: readonly BuildRun[], build: Build) =>
  runs.filter((run) => run.build === build.name)

const FINISHED = new Set(["Succeeded", "Failed", "Cancelled"])

/** The branch the Build builds: what its default branch resolved to, or the ref it names. */
export function branchOf(build: Build): string | undefined {
  const named = build.gitRef && build.gitRef !== "HEAD" ? build.gitRef : undefined
  const name = (named ?? build.resolvedRef)?.replace(/^refs\/(heads|tags)\//, "")
  return name === "HEAD" ? undefined : name
}

/** Why the Build cannot build, unless a run is under way. */
export function buildProblem(build: Build, latest: BuildRun | undefined) {
  if (latest && (!latest.phase || !FINISHED.has(latest.phase))) return undefined
  return build.problem ?? undefined
}

/** Milliseconds from start to finish, or to `now` while it runs. */
export function durationOf(run: BuildRun, now: number): number | undefined {
  if (!run.startedAt) return undefined
  const end = run.finishedAt ? Date.parse(run.finishedAt) : now
  const ms = end - Date.parse(run.startedAt)
  return Number.isFinite(ms) && ms >= 0 ? ms : undefined
}

/** Whether a run came to an end. */
export const runFinished = (run: BuildRun) =>
  run.phase === "Succeeded" || run.phase === "Failed" || run.phase === "Cancelled"

/** The phase to show first: the failed one, else the one under way. */
export const focusPhase = (phases: readonly BuildPhase[]) =>
  phases.find((p) => p.state === "failed") ?? phases.find((p) => p.state === "running")

/** Each phase's share of the progress bar: its time, with a floor so a short phase, or one not
 * timed yet, stays visible. */
export function phaseWeights(phases: readonly BuildPhase[]): number[] {
  const total = phases.reduce((sum, p) => sum + (p.seconds ?? 0), 0)
  const floor = Math.max(total * 0.06, 1)
  const pending = Math.max(total * 0.12, 1)
  return phases.map((p) =>
    p.state === "waiting" || p.state === "skipped" ? pending : Math.max(p.seconds ?? 0, floor),
  )
}

/** A step, or a run of cached steps folded into one entry. */
export type StepEntry = { step: BuildStep } | { cached: BuildStep[] }

/** Steps in order, each run of two or more cached steps folded into one entry. */
export function foldCached(steps: readonly BuildStep[]): StepEntry[] {
  const out: StepEntry[] = []
  for (const step of steps) {
    const last = out.at(-1)
    if (step.cached && last && "cached" in last) last.cached.push(step)
    else out.push(step.cached ? { cached: [step] } : { step })
  }
  return out.map((entry) => {
    const [only, ...more] = "cached" in entry ? entry.cached : []
    return only && more.length === 0 ? { step: only } : entry
  })
}

/** Which kind of `BuildKit` step `name` is, with the part that names what it works on. */
export type StepKind =
  | { kind: "from" | "copy" | "workdir" | "metadata"; detail: string }
  | { kind: "dockerfile" | "context" | "export" }
  | { kind: "run"; command: string }
  | { kind: "other"; name: string }

const library = (image: string) => image.replace(/^docker\.io\/library\//, "")

const NUMBERED: Record<string, (rest: string) => StepKind> = {
  FROM: (rest) => ({ kind: "from", detail: library(rest) }),
  RUN: (rest) => ({ kind: "run", command: rest }),
  COPY: (rest) => ({ kind: "copy", detail: `COPY ${rest}` }),
  WORKDIR: (rest) => ({ kind: "workdir", detail: `WORKDIR ${rest}` }),
}

const PLAIN: [RegExp, (match: RegExpExecArray) => StepKind][] = [
  [/^\[internal\] load build definition/, () => ({ kind: "dockerfile" })],
  [
    /^\[internal\] load metadata for (.*)$/,
    (m) => ({ kind: "metadata", detail: library(m[1] ?? "") }),
  ],
  [/^\[internal\] load build context/, () => ({ kind: "context" })],
  [/^exporting to image/, () => ({ kind: "export" })],
]

/** A `BuildKit` step's name, such as `[2/6] RUN npm ci`, read into what it does. */
export function stepKind(name: string): StepKind {
  const numbered = /^\[\d+\/\d+\]\s+(\S+)\s*(.*)$/.exec(name)
  if (numbered) {
    const [, verb = "", rest = ""] = numbered
    return NUMBERED[verb]?.(rest) ?? { kind: "other", name: `${verb} ${rest}`.trim() }
  }
  for (const [pattern, kind] of PLAIN) {
    const match = pattern.exec(name)
    if (match) return kind(match)
  }
  return { kind: "other", name }
}

/** The update of the "Auto-deploy new builds" switch, on or off. */
export const newBuildsUpdate = (build: Build, on: boolean, keelWebhook: string): Schemas.Update =>
  on
    ? { type: "newBuilds", build: build.name, webhook: build.keelWebhooks[0] ?? keelWebhook }
    : { type: "off" }

/** Whether Keel deploys `service`'s new builds: an image policy Zeabur set keeps the old tag. */
export const takesNewBuilds = (service: Service) => {
  const kind = service.imageUpdates?.setting?.type
  return kind === "newBuilds" || kind === "other"
}

/** A Keel policy set outside Zeabur, to name beside the switch. */
export const foreignPolicy = (service: Service) => {
  const setting = service.imageUpdates?.setting
  return setting?.type === "other" ? setting.policy : undefined
}

/** A commit's or an uploaded folder's short form. */
export const shortSha = (sha?: string | null) =>
  sha ? sha.replace(/^sha256:/, "").slice(0, 7) : undefined

/** What the build's `Ready=False` condition says, when it says something. */
export function notReadyMessage(build: Build): string | undefined {
  return (
    build.conditions.find((c) => c.type === "Ready" && c.status === "False")?.message ?? undefined
  )
}

export interface SourceTrouble {
  as: "retrying" | "builderMissing" | "sourceFailed" | "notReady"
  /** The key the Git host refused. */
  refused?: NonNullable<Build["rejectedCredentials"]>
  message?: string
}

/** Why a new build cannot start. A run under way or failed speaks for itself. */
export function sourceTrouble(build: Build, latest?: BuildRun): SourceTrouble | undefined {
  const refused = build.rejectedCredentials ?? undefined
  const problem = buildProblem(build, latest)
  if (problem) return { as: troubleKind(problem), refused, message: problem.message ?? undefined }
  const quiet = latest !== undefined && latest.phase !== "Succeeded"
  const message = quiet ? undefined : notReadyMessage(build)
  if (refused) return { as: "sourceFailed", refused, message }
  return message ? { as: "notReady", message } : undefined
}

function troubleKind(problem: NonNullable<Build["problem"]>): SourceTrouble["as"] {
  if (!problem.lasting) return "retrying"
  return problem.condition === "BuilderReady" ? "builderMissing" : "sourceFailed"
}

const REASON_KEYS = {
  PlanFailed: "builds.reason.PlanFailed",
  SourceFailed: "builds.reason.SourceFailed",
  RegistryCredentialsMissing: "builds.reason.RegistryCredentialsMissing",
  Timeout: "builds.reason.Timeout",
  BuildFailed: "builds.reason.BuildFailed",
  InfraError: "builds.reason.InfraError",
  BuildkitdNotStarted: "builds.reason.BuildkitdNotStarted",
  QuotaExceeded: "builds.reason.QuotaExceeded",
  BuildkitdStarting: "builds.reason.BuildkitdStarting",
  Cancelled: "builds.reason.Cancelled",
  OutOfMemory: "builds.reason.OutOfMemory",
} as const

type ReasonKey = (typeof REASON_KEYS)[keyof typeof REASON_KEYS] | "builds.reason.other"

/** The message key that says in a sentence why a run waited or failed; one for the rest. */
export function reasonKey(reason: string | null | undefined): ReasonKey {
  return REASON_KEYS[reason as keyof typeof REASON_KEYS] ?? "builds.reason.other"
}

/** Why a plan with AI stopped, as Zeabur Builder's `PlanStop` names it. */
const PLAN_STOPS = [
  "ModelKeyMissing",
  "ModelFailed",
  "NoAppFound",
  "SeveralApps",
  "NeedsBuildVariable",
  "NeedsPrivateDependency",
  "UnsupportedPlatform",
  "BudgetSpent",
  "BuildKeepsFailing",
] as const

type PlanStop = (typeof PLAN_STOPS)[number]

/** Why a plan with AI stopped; nothing for a plan that did not, and for a reason Zeabur does not know. */
export const planStop = (plan: BuildRun["plan"]): PlanStop | undefined =>
  PLAN_STOPS.find((stop) => stop === plan?.stopped)

/** What the AI provider refused in this plan. */
export const refusedBy = (plan: BuildRun["plan"]): "key" | "model" | undefined =>
  plan?.keyRefused ? "key" : plan?.modelUnknown ? "model" : undefined

/** What of the project's builds was not read; nothing when Zeabur Builder is not installed. */
export function buildErrors(data: Schemas.ProjectBuilds | undefined): Schemas.Status[] {
  if (!data || isNotInstalled(data.error)) return []
  const unread = [data.error, unreadError(data.runs)].filter((error) => error != null)
  return [...unread, ...data.errors]
}
