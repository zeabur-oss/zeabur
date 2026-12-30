import type { Schemas } from "@/api/client"
import { scalingFor } from "@/model/scaling"
import { rules } from "@/api/rules"
import { kubeAmount } from "@/lib/amount"
import { textProblem } from "@/model/rules"
import { parseQuantity } from "@/lib/amount"
import { isRefused, listItems, loadedValue, unreadError } from "@/lib/status"
import { healthRank, serviceTitle, type Health, type Service } from "@/model/service"

export type ProjectIconName = Schemas.ProjectIcon

/** In the picker's order (zeabur-model `ProjectIcon::ALL`). */
export const projectOrders = ["changed", "memory", "cpu", "name"] as const

/** The search of the projects list. */
export interface ProjectsSearch {
  q?: string
  sort?: (typeof projectOrders)[number]
}

export const projectIcons: readonly ProjectIconName[] = [
  "folder",
  "globe",
  "storefront",
  "rocket",
  "cube",
  "database",
  "cloud",
  "code",
  "terminal",
  "chart",
  "chat",
  "book",
  "flask",
  "game",
  "heart",
  "briefcase",
]

export function projectTitle(
  project: Pick<Schemas.ProjectSummary, "name" | "displayName"> | undefined,
  name: string,
): string {
  return project?.displayName ?? name
}

/** A project named in a sentence: its title, and its namespace beside it when the two differ, so
 * every project in one sentence is named the same way. */
export function projectMention(
  project: Pick<Schemas.ProjectSummary, "name" | "displayName"> | undefined,
  name: string,
): { title: string; namespace?: string } {
  const title = projectTitle(project, name)
  return title === name ? { title } : { title, namespace: name }
}

/** Leaves out the projects whose contents kube-apiserver refused to the person. */
export const readable = (items: readonly Schemas.ProjectSummary[]) =>
  items.filter((p) => !isRefused(unreadError(p.workloads)))

/** Its services; empty when they were not read, which `standing` says. */
export const servicesIn = (project: ProjectSummary): Schemas.ServiceSummary[] =>
  loadedValue(project.workloads)?.services ?? []

/** Its public addresses, the main one first; empty when they were not read. */
export const domainsIn = (project: ProjectSummary): Schemas.ProjectDomain[] =>
  listItems(loadedValue(project.workloads)?.domains) ?? []

/** How the project is: its worst health, `unread` when nothing in it was read this time, or
 * `partial` when what was read is fine but the rest is not known. */
export function standing(project: ProjectSummary): Health | "unread" | "partial" | undefined {
  const error = unreadError(project.workloads)
  if (error) return isRefused(error) ? undefined : "unread"
  const workloads = loadedValue(project.workloads)
  if (!workloads) return undefined
  const { health, errors } = workloads
  return health.worst === "ok" && errors.length > 0 ? "partial" : health.worst
}

/** The namespaces that are not projects, without the ones the person may not read. */
export const otherNamespaces = (items: readonly Schemas.ProjectSummary[], showSystem: boolean) =>
  items.filter((p) => !p.adopted && !p.canRead?.denied && (showSystem || !p.system))

/** `unknown` offers it: the plan's dry run decides. */
export const mayChange = (namespace: Pick<Schemas.ProjectNamespace, "canChange">) =>
  !namespace.canChange.denied

export const mayAdopt = (namespace: Pick<Schemas.ProjectNamespace, "canAdopt">) =>
  !namespace.canAdopt.denied

export const namespaceOps = new Set<Schemas.Change["op"]>([
  "adopt",
  "unadopt",
  "deleteProject",
  "forceDeleteProject",
  "details",
  "buildLimits",
  "warnRestricted",
  "createProject",
])

/** A project plan can also grant or revoke the controller's role. */
export const changesBuilds = (plan?: Pick<Schemas.PlanResponse, "objects">) =>
  plan?.objects.some((object) => object.target.kind === "RoleBinding")

export type BuildLimit = "buildMemory" | "buildCpu"

type BuildRoom = Pick<Schemas.ProjectNamespace, "maxBuildMemoryBytes" | "maxBuildCpuMillicores">

const GIB = 2 ** 30

/** A saved build limit in the unit its field has beside it: GiB, or cores. */
export function buildNumber(kind: BuildLimit, saved: string): string {
  const amount =
    kind === "buildMemory"
      ? (parseQuantity(saved) ?? 0) / GIB
      : (parseQuantity(saved, -3) ?? 0) / 1000
  return String(Number(amount.toFixed(3)))
}

/** A number of GiB or cores as Kubernetes writes it, to a whole MiB or thousandth of a core. */
export const buildQuantity = (kind: BuildLimit, typed: string): string =>
  kind === "buildMemory"
    ? kubeAmount(Math.round(Number(typed) * 1024) * 2 ** 20, "bytes")
    : kubeAmount(Number(typed), "cpu")

/** The most one server has to give, in GiB or cores. */
export function buildMost(kind: BuildLimit, room: BuildRoom): number | undefined {
  const [amount, unit] =
    kind === "buildMemory" ? [room.maxBuildMemoryBytes, GIB] : [room.maxBuildCpuMillicores, 1000]
  return amount == null ? undefined : amount / unit
}

/** What is wrong with a number of GiB or cores: not above zero once written as Kubernetes keeps
 * it, or more than the largest server has. The plan checks it again. */
export function buildLimitProblem(
  kind: BuildLimit,
  typed: string,
  room: BuildRoom,
): "invalid" | "tooLarge" | undefined {
  if (
    !/^(\d+\.?\d*|\.\d+)$/.test(typed) ||
    (parseQuantity(buildQuantity(kind, typed), -3) ?? 0) <= 0
  )
    return "invalid"
  const most = buildMost(kind, room)
  return most !== undefined && Number(typed) > most ? "tooLarge" : undefined
}

/** The plan change for the build limits a form holds; an empty field removes its annotation. */
export function buildLimitsChange(values: {
  buildMemory: string
  buildCpu: string
}): Extract<Schemas.Change, { op: "buildLimits" }> {
  return {
    op: "buildLimits",
    buildMemory: values.buildMemory.trim() || undefined,
    buildCpu: values.buildCpu.trim() || undefined,
  }
}

export const DISPLAY_NAME_MAX = rules["Change.createProject.displayName"].maxLength

/** Why a new project's name won't do, by the rule the server describes; the server refuses the
 * names Kubernetes keeps for itself. */
export function newProjectProblem(
  name: string,
  taken: readonly string[],
): "empty" | "long" | "invalid" | "taken" | undefined {
  if (name === "") return "empty"
  const problem = textProblem(name, rules.ProjectName)
  if (problem) return problem
  return taken.includes(name) ? "taken" : undefined
}

/** The name in the cluster for a project called `title`, with `-2`, `-3`… past those taken; empty
 * when the title has no Latin letter or digit to make one of. */
export function projectNameFrom(title: string, taken: readonly string[]): string {
  const base = title
    .normalize("NFKD")
    .replace(/\p{Mark}+/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, rules.ProjectName.maxLength - 3)
    .replace(/^-+|-+$/g, "")
  if (base === "" || !taken.includes(base)) return base
  for (let n = 2; ; n += 1) if (!taken.includes(`${base}-${n}`)) return `${base}-${n}`
}

type ProjectSummary = Schemas.ProjectSummary

/** Whether its name, display name or one of its domains holds `needle` (lower case). */
export function matchesProject(project: ProjectSummary, needle: string): boolean {
  if (!needle) return true
  return [project.name, project.displayName ?? "", ...domainsIn(project).map((d) => d.host)]
    .join(" ")
    .toLowerCase()
    .includes(needle)
}

/** Its worst service's place in the health order; a project not fully read sorts with the ones
 * that need a look. */
export function projectRank(project: ProjectSummary) {
  const state = standing(project) ?? "ok"
  return healthRank[state === "unread" || state === "partial" ? "warn" : state]
}

/** What the pods of each project use now, by namespace. */
export type UseByProject = ReadonlyMap<string, Schemas.Resources>

export type ProjectOrder = "attention" | "changed" | "memory" | "cpu" | "name"

/** Those that need a look first, the newest change, the most used, or by name. A project whose
 * value is not known comes last, and ties go by name. */
export function compareProjects(
  a: ProjectSummary,
  b: ProjectSummary,
  order: ProjectOrder,
  use?: UseByProject,
): number {
  const most = (of: (project: ProjectSummary) => number | undefined) =>
    (of(b) ?? -1) - (of(a) ?? -1)
  const by = {
    attention: () => projectRank(a) - projectRank(b),
    changed: () =>
      most((p) => {
        const at = loadedValue(p.workloads)?.changedAt
        return at ? Date.parse(at) : undefined
      }),
    memory: () => most((p) => use?.get(p.name)?.memoryBytes),
    cpu: () => most((p) => use?.get(p.name)?.cpuMillicores),
    name: () => 0,
  }
  return by[order]() || projectTitle(a, a.name).localeCompare(projectTitle(b, b.name))
}

/** A project's state in a few words: the worst thing in it, how many services have it, and the
 * service's name when it is one. */
export type ProjectState =
  | { word: "deleting" | "unread" | "partial" | "empty" | "running" | "paused"; health: Health }
  | { word: "failing" | "notReady" | "rolling"; health: Health; count: number; service?: string }

export function projectState(project: ProjectSummary): ProjectState | undefined {
  if (project.deleting) return { word: "deleting", health: "progress" }
  const state = standing(project)
  if (state === "unread" || state === "partial") return { word: state, health: "idle" }
  const workloads = loadedValue(project.workloads)
  if (!workloads || !state) return undefined
  const { health, services } = workloads
  if (health.services === 0) return { word: "empty", health: "idle" }
  for (const [word, worst, count] of [
    ["failing", "fail", health.failing],
    ["notReady", "warn", health.warning],
    ["rolling", "progress", health.progressing],
  ] as const) {
    if (count === 0) continue
    // More than one can have it when a database's own workload does: then none is named.
    const [service, another] = services.filter((s) => s.health === worst)
    return {
      word,
      health: worst,
      count,
      service: count === 1 && service && !another ? serviceTitle(service) : undefined,
    }
  }
  return workloads.paused ? { word: "paused", health: "idle" } : { word: "running", health: "ok" }
}

/** What pausing a whole project does to each service: stopped, still started by its schedule,
 * scaled back by the tool that manages it, or not one that can be paused. */
export function pausingOf(
  services: readonly Service[],
  rules?: Schemas.ProjectScaling,
): {
  scaled: string[]
  pausable: Service[]
  scheduled: string[]
  managed: { tool: string; names: string[] }[]
  others: string[]
} {
  const pausable: Service[] = []
  const scaled: string[] = []
  const managed = new Map<string, string[]>()
  for (const service of services) {
    const { name, kind, provenance } = service
    if (kind !== "Deployment" && kind !== "StatefulSet") continue
    const { rule, horizontal } = scalingFor(rules, service)
    if (rule || horizontal) scaled.push(name)
    else if ((service.replicas?.desired ?? 0) > 0) {
      if (provenance.tool)
        managed.set(provenance.tool, [...(managed.get(provenance.tool) ?? []), name])
      else pausable.push(service)
    }
  }
  return {
    pausable,
    scaled,
    scheduled: services
      .filter((s) => s.kind === "CronJob" && !s.schedule?.suspended)
      .map((s) => s.name),
    managed: [...managed].map(([tool, names]) => ({ tool, names })),
    others: services.filter((s) => s.kind === "DaemonSet").map((s) => s.name),
  }
}
