import type { Schemas } from "@/api/client"
import { parseQuantity } from "@/lib/amount"
import type { Database, Engine } from "@/model/databases"

export interface Resources {
  requests: { cpu?: string; memory?: string }
  limits: { cpu?: string; memory?: string }
}

const cores = (quantity: string): number => (parseQuantity(quantity, -3) ?? 0) / 1000

/** The least memory limit that holds Dragonfly's `maxmemory`: 320 MiB for each thread, which is
 * one per core of the CPU limit, and at least one. */
export function dragonflyLeastMemory(limits: Resources["limits"]): string {
  const cpu = limits.cpu ? cores(limits.cpu) : 0
  return `${Math.max(1, Math.ceil(cpu)) * 320}Mi`
}

export interface DatabaseShape {
  members: number
  /** Per member; unchanged when absent. */
  resources?: Resources
  /** Per member, as `5Gi`. */
  storage: string
}

/** What each member reserves and may use, as the settings form types it; empty for unset. */
export interface Amounts {
  cpuRequest: string
  cpuLimit: string
  memoryRequest: string
  memoryLimit: string
}

/** The amounts the database's object asks for per member. */
export function amountsOf(database: Database): Amounts {
  // The operator's object may hold a quantity as a JSON number, such as `cpu: 1`.
  const resources = (database.resources ?? {}) as {
    requests?: Record<string, string | number>
    limits?: Record<string, string | number>
  }
  const text = (value: string | number | undefined) => (value === undefined ? "" : String(value))
  return {
    cpuRequest: text(resources.requests?.cpu),
    cpuLimit: text(resources.limits?.cpu),
    memoryRequest: text(resources.requests?.memory),
    memoryLimit: text(resources.limits?.memory),
  }
}

/** `amounts` as the object's `resources`, without the unset ones. */
export function resourcesOf(amounts: Amounts): Resources {
  const set = (entries: Record<string, string>) =>
    Object.fromEntries(
      Object.entries(entries).flatMap(([k, v]) => (v.trim() ? [[k, v.trim()]] : [])),
    )
  return {
    requests: set({ cpu: amounts.cpuRequest, memory: amounts.memoryRequest }),
    limits: set({ cpu: amounts.cpuLimit, memory: amounts.memoryLimit }),
  }
}

/** A volume can grow, not shrink. */
export function storageProblem(current: string | null | undefined, next: string) {
  const bytes = parseQuantity(next)
  if (bytes === undefined || bytes <= 0) return "invalid" as const
  const now = current ? parseQuantity(current) : undefined
  return now !== undefined && bytes < now ? ("shrink" as const) : undefined
}

/** Engines whose volumes do not grow from the database's object: the Dragonfly Operator keeps
 * a StatefulSet's claim template, which Kubernetes does not change. */
export const storageFixed = (engine: Engine) => engine === "dragonfly"

/** The form that gives the database `shape`: instances, the size of each, and its storage. */
export const shapeForm = (shape: DatabaseShape): Schemas.DatabaseShapeForm => ({
  members: shape.members,
  resources: shape.resources,
  storage: shape.storage.trim(),
})
