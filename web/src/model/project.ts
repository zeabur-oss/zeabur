import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { kubeAmount } from "@/lib/amount"
import { textProblem } from "@/model/rules"
import { parseQuantity } from "@/lib/amount"
import { isRefused, loadedValue, unreadError } from "@/lib/status"
import { healthRank, type Health, type Service } from "@/model/service"

export type ProjectIconName = Schemas.ProjectIcon

/** In the picker's order (zeabur-model `ProjectIcon::ALL`). */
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

/** The namespaces that are not projects, without the ones kube-apiserver refuses to adopt. */
export function otherNamespaces(
  items: readonly Schemas.ProjectSummary[],
  showSystem: boolean,
): { name: string; icon?: ProjectIconName | null; adoptable: boolean }[] {
  return items
    .filter((p) => !p.adopted && !p.canAdopt?.denied && (showSystem || !p.system))
    .map((p) => ({ name: p.name, icon: p.icon, adoptable: !p.system }))
}

/** Every namespace that is not a project, if there is one, is refused to adopt. */
export function mayAdoptNone(items: readonly Schemas.ProjectSummary[]) {
  const others = items.filter((p) => !p.adopted && !p.system)
  return others.length > 0 && others.every((p) => p.canAdopt?.denied === true)
}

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

/** Whether Builder takes it as a build limit: a Kubernetes quantity above zero (zeabur-model
 * `is_build_quantity`). */
export function isBuildQuantity(value: string): boolean {
  return (parseQuantity(value) ?? 0) > 0
}

export type BuildLimit = "buildMemory" | "buildCpu"

/** The largest node's room, as the namespace says it; the plan checks it again. */
export function buildCeiling(
  namespace: Pick<Schemas.ProjectNamespace, "maxBuildMemoryBytes" | "maxBuildCpuMillicores">,
): { buildMemory?: string; buildCpu?: string } {
  const { maxBuildMemoryBytes: memory, maxBuildCpuMillicores: cpu } = namespace
  return {
    buildMemory:
      memory == null ? undefined : kubeAmount(Math.floor(memory / 2 ** 20) * 2 ** 20, "bytes"),
    buildCpu: cpu == null ? undefined : kubeAmount(cpu / 1000, "cpu"),
  }
}

/** What is wrong with a build limit as typed: not a quantity above zero, or more than the
 * largest node has. */
export function buildLimitProblem(
  kind: BuildLimit,
  value: string,
  namespace: Pick<Schemas.ProjectNamespace, "maxBuildMemoryBytes" | "maxBuildCpuMillicores">,
): "invalid" | "tooLarge" | undefined {
  const text = value.trim()
  if (text === "") return undefined
  if (!isBuildQuantity(text)) return "invalid"
  if (kind === "buildMemory") {
    const bytes = parseQuantity(text)
    const max = namespace.maxBuildMemoryBytes
    return bytes !== undefined && max != null && bytes > max ? "tooLarge" : undefined
  }
  const match = /^\+?(\d+(?:\.\d*)?|\.\d+)(m)?$/.exec(text)
  const max = namespace.maxBuildCpuMillicores
  if (!match || max == null) return undefined
  return Number(match[1]) * (match[2] ? 1 : 1000) > max ? "tooLarge" : undefined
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

/** Restarts summed over its services; absent when its workloads were not read. */
export const restartsIn = (project: ProjectSummary) =>
  loadedValue(project.workloads)?.services.reduce((sum, service) => sum + service.restarts, 0)

/** Whether its name, display name, namespace or one of `hosts` holds `needle` (lower case). */
export function matchesProject(project: ProjectSummary, hosts: string[], needle: string): boolean {
  if (!needle) return true
  return [project.name, project.displayName ?? "", ...hosts]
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
const named = (p: ProjectSummary) => p.displayName ?? p.name

/** Failing first, or by name; `descending` turns the order around, ties stay by name. */
export function compareProjects(
  a: ProjectSummary,
  b: ProjectSummary,
  sort: "health" | "name",
  descending: boolean,
): number {
  const sign = descending ? -1 : 1
  if (sort === "health") {
    return sign * (projectRank(a) - projectRank(b)) || named(a).localeCompare(named(b))
  }
  return sign * named(a).localeCompare(named(b))
}

/** What pausing a whole project does to each service: stopped, still started by its schedule,
 * scaled back by the tool that manages it, or not one that can be paused. */
export function pausingOf(services: readonly Service[]): {
  pausable: Service[]
  scheduled: string[]
  managed: { tool: string; names: string[] }[]
  others: string[]
} {
  const running = services.filter(
    (s) => (s.kind === "Deployment" || s.kind === "StatefulSet") && (s.replicas?.desired ?? 0) > 0,
  )
  const managed = new Map<string, string[]>()
  for (const { name, provenance } of running)
    if (provenance.tool)
      managed.set(provenance.tool, [...(managed.get(provenance.tool) ?? []), name])
  return {
    pausable: running.filter((s) => !s.provenance.tool),
    scheduled: services
      .filter((s) => s.kind === "CronJob" && !s.schedule?.suspended)
      .map((s) => s.name),
    managed: [...managed].map(([tool, names]) => ({ tool, names })),
    others: services.filter((s) => s.kind === "DaemonSet").map((s) => s.name),
  }
}
