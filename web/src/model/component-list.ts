// The components page: which components are installed, the state of each, and the order.
import type { Schemas } from "@/api/client"
import { needOf } from "@/model/component-state"
import type { Health } from "@/model/service"

/** What this tab does to a component, or how that ended. */
export type Job = { action: Schemas.ComponentAction; state: "running" | "stopped" }

/** `installed`: it is there, and nothing says whether it serves. */
export type ComponentWord =
  | "installFailed"
  | "removeFailed"
  | "down"
  | "incomplete"
  | "changed"
  | "installing"
  | "removing"
  | "update"
  | "running"
  | "installed"

export type ComponentEntry = {
  component: Schemas.Component
  capability: Schemas.Capability
  /** Absent when it is not installed. */
  installed?: {
    installation?: Schemas.Installation
    word: ComponentWord
    health: Health
    /** The workload without a ready replica, of a component that is down. */
    down?: Schemas.ObjectReference
  }
}

/** The purposes the page lists components by, each with its capabilities. */
const groups = {
  network: ["ingress", "certificates"],
  observability: ["metrics", "logs", "request-metrics", "uptime-probes", "observability-operator"],
  deploy: ["builds", "image-updates", "config-reload"],
  data: ["databases", "object-storage", "replicated-storage", "local-storage"],
  backup: ["volume-backup"],
  scaling: ["event-autoscaling", "resource-recommendations"],
  security: ["intrusion-prevention", "runtime-security", "vulnerability-scanning"],
  cluster: ["node-updates", "external-secrets", "remote-access"],
} as const

type ComponentGroup = keyof typeof groups | "other"
const groupKeys: ComponentGroup[] = [...(Object.keys(groups) as (keyof typeof groups)[]), "other"]

const groupOf = ({ capability }: ComponentEntry): ComponentGroup =>
  groupKeys.find(
    (key) => key !== "other" && (groups[key] as readonly string[]).includes(capability.name),
  ) ?? "other"

/** A component that others install and use. While one of them is there, it has no row unless it
 * needs a person. */
const partOf: Record<string, readonly string[]> = {
  "victoria-metrics-operator": ["victoria-metrics", "victoria-logs"],
}

/** The components installed with `id`. */
export const partsOf = (id: string) =>
  Object.keys(partOf).filter((part) => partOf[part]?.includes(id))

/** A removal keeps the CRDs, so CRDs alone are not an installed component. */
const isInstalled = (installation: Schemas.Installation) =>
  installation.running ||
  installation.source === "zeabur" ||
  (installation.unstarted?.length ?? 0) > 0

const healthOf: Record<Exclude<ComponentWord, "update">, Health> = {
  installFailed: "fail",
  removeFailed: "fail",
  down: "fail",
  incomplete: "warn",
  changed: "warn",
  installing: "progress",
  removing: "progress",
  running: "ok",
  installed: "idle",
}

const jobWords: Record<Job["state"], Record<Schemas.ComponentAction, ComponentWord>> = {
  running: { install: "installing", remove: "removing" },
  stopped: { install: "installFailed", remove: "removeFailed" },
}

function wordOf(
  installation: Schemas.Installation | undefined,
  health: Schemas.ComponentHealth | undefined,
): ComponentWord {
  const need = needOf(installation, Boolean(health?.down))
  if (need === "apply") return installation?.unstarted?.length ? "incomplete" : "changed"
  return need ?? (health ? "running" : "installed")
}

function stateOf(
  installation: Schemas.Installation | undefined,
  health: Schemas.ComponentHealth | undefined,
  job: Job | undefined,
): NonNullable<ComponentEntry["installed"]> {
  const word = job ? jobWords[job.state][job.action] : wordOf(installation, health)
  return {
    installation,
    word,
    health: word === "update" ? (health ? "ok" : "idle") : healthOf[word],
    down: word === "down" ? (health?.down ?? undefined) : undefined,
  }
}

/** Every component of the catalog, with what is installed of it. `health` is absent while it is
 * not read, and then no component shows as running. */
export const entriesOf = (
  capabilities: Schemas.Capability[],
  health: Schemas.ComponentHealth[] | undefined,
  jobs: ReadonlyMap<string, Job>,
): ComponentEntry[] =>
  capabilities.flatMap((capability) =>
    capability.components.map((component) => {
      const installation = capability.installations.find(
        (i) => i.component === component.id && isInstalled(i),
      )
      const job = jobs.get(component.id)
      if (!installation && !job) return { component, capability }
      const state = health?.find((h) => h.component === component.id)
      return { component, capability, installed: stateOf(installation, state, job) }
    }),
  )

const order: ComponentWord[][] = [
  ["installFailed", "removeFailed", "down"],
  ["incomplete", "changed", "installing", "removing"],
  ["update"],
]
const rankOf = (word: ComponentWord) => {
  const rank = order.findIndex((words) => words.includes(word))
  return rank < 0 ? order.length : rank
}

const byGroup = (a: ComponentEntry, b: ComponentEntry) =>
  groupKeys.indexOf(groupOf(a)) - groupKeys.indexOf(groupOf(b))

/** The installed components: what is down first, then what needs a decision, then updates. */
export function installedOf(entries: ComponentEntry[]) {
  const there = new Set(entries.filter((e) => e.installed).map((e) => e.component.id))
  return entries
    .filter((e): e is ComponentEntry & Required<Pick<ComponentEntry, "installed">> => {
      if (!e.installed) return false
      const users = partOf[e.component.id]
      const quiet = e.installed.word === "running" || e.installed.word === "installed"
      return !(quiet && users?.some((id) => there.has(id)))
    })
    .sort((a, b) => rankOf(a.installed.word) - rankOf(b.installed.word) || byGroup(a, b))
}

/** The other components by purpose. A component that only others use is not one to install. */
export function installableOf(entries: ComponentEntry[]) {
  const rest = entries.filter((e) => !e.installed && !partOf[e.component.id])
  return groupKeys
    .map((key) => ({ key, items: rest.filter((e) => groupOf(e) === key) }))
    .filter((group) => group.items.length > 0)
}

/** The idle memory of `entries` together, as Zeabur Catalog measured it. */
export const idleMemory = (entries: ComponentEntry[]) =>
  entries.reduce((sum, e) => sum + (e.component.memory?.idle.memoryBytes ?? 0), 0)

/** No component of its capability runs on this cluster. */
export const notHere = ({ capability, installed }: ComponentEntry) =>
  !installed && !capability.existing && !capability.install
