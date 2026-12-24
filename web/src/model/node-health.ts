// How full a node or a volume is. The thresholds and the judgement come from the server
// (`GET /cluster/nodes`: `thresholds`, each node's `issues`).
import type { Schemas } from "@/api/client"
import type { Health } from "@/model/service"
import { memoryOf, millicoresOf } from "@/lib/amount"

type NodeView = Schemas.NodeView
type DiskUsage = Schemas.DiskUsage

const share = (part: number | undefined, whole: number) =>
  whole > 0 && part !== undefined ? part / whole : undefined

export function fillHealth(ratio: number | undefined, { warn, fail }: Schemas.Threshold): Health {
  if (ratio === undefined) return "ok"
  return ratio >= fail ? "fail" : ratio >= warn ? "warn" : "ok"
}

export const diskShare = (disk: DiskUsage | null | undefined) =>
  disk ? share(disk.capacityBytes - disk.availableBytes, disk.capacityBytes) : undefined

/** A node's memory use over its capacity. The node's figure counts the system's processes,
 * which allocatable leaves out, so over allocatable it can pass 100% on a healthy node. */
export function memoryUsed(node: NodeView): number | undefined {
  return share(memoryOf(node.usage), memoryOf(node.capacity) ?? 0)
}

/** A node's memory scale in bytes: its capacity, what is allocatable, and the system reserve
 * between them. */
export function memoryScale(node: NodeView) {
  const capacity = memoryOf(node.capacity) ?? 0
  const allocatable = memoryOf(node.allocatable) ?? 0
  return { capacity, allocatable, reserve: Math.max(capacity - allocatable, 0) }
}

/** What pods reserve of a node's memory, over allocatable, as the scheduler counts it.
 * `headroom` is negative when the requests pass allocatable. */
export function memoryReserved(node: NodeView) {
  const requests = memoryOf(node.requests)
  const allocatable = memoryOf(node.allocatable) ?? 0
  if (requests === undefined) return undefined
  return {
    requests,
    allocatable,
    share: share(requests, allocatable),
    headroom: allocatable - requests,
  }
}

/** The parts of a node's memory, in this order: the system, Zeabur's components, the services
 * and what is not in use. They add up to its capacity; the last is what is left, not the
 * memory the host reports available. */
export const MEMORY_PARTS = ["system", "components", "services", "free"] as const

/** A node's memory in `MEMORY_PARTS` order, in bytes; `undefined` when the server could not
 * split it. */
export function memoryParts(node: NodeView): number[] | undefined {
  const m = node.memory
  if (!m) return undefined
  return [m.systemBytes, m.componentsBytes, m.servicesBytes, m.freeBytes]
}

/** Whether the kubelet says the node is under memory pressure. */
export const memoryPressure = (node: NodeView) =>
  node.conditions.some((c) => c.type === "MemoryPressure" && c.status === "True")

/** What leads a bar: measured use over `whole` when there is one, coloured by how full it is; else
 * what pods reserve of what is allocatable, which only says whether new pods fit. What is
 * allocatable is the end of `whole`, after the system reserve, so the mark for the requests
 * starts there. */
export function gaugeFill({
  whole,
  allocatable,
  requests,
  usage,
  limits,
  tight,
}: {
  whole: number
  allocatable: number
  requests?: number
  usage?: number
  limits?: { warn: number; fail: number }
  tight: number
}) {
  const used = share(usage, whole)
  const reserved = share(requests, allocatable)
  const full = (reserved ?? 0) >= tight
  if (used !== undefined)
    return {
      lead: used,
      mark:
        requests === undefined
          ? undefined
          : Math.min(share(whole - allocatable + requests, whole) ?? 0, 1),
      /** The system reserve's share of the bar, at its start; only when use leads. */
      reserve: share(whole - allocatable, whole),
      reserved,
      tight: full,
      health: limits ? fillHealth(used, limits) : ("ok" as Health),
    }
  return {
    lead: reserved,
    mark: undefined,
    reserve: undefined,
    reserved: undefined,
    tight: full,
    health: full ? ("warn" as Health) : ("ok" as Health),
  }
}

export type GaugeFill = ReturnType<typeof gaugeFill>

/** From these shares on, a bar of a node takes the warning colour, then the severe one. */
export const BAR_LIMITS = { warning: 0.8, severe: 0.9 } as const

export interface Fill {
  /** `reserved` is what pods reserve, which stands in for use that was not measured. */
  basis: "used" | "reserved"
  amount: number
  whole: number
  share: number
}

function fill(basis: Fill["basis"], amount?: number, whole?: number): Fill | undefined {
  const ratio = share(amount, whole ?? 0)
  return ratio === undefined || amount === undefined || whole === undefined
    ? undefined
    : { basis, amount, whole, share: ratio }
}

/** How full a node is; `undefined` when neither its use nor its reservations were read. Memory is
 * over the capacity, because its use counts the system's processes. */
export function nodeFill(node: NodeView, of: "cpu" | "memory" | "disk"): Fill | undefined {
  if (of === "disk")
    return node.disk
      ? fill("used", node.disk.capacityBytes - node.disk.availableBytes, node.disk.capacityBytes)
      : undefined
  const read = of === "cpu" ? millicoresOf : memoryOf
  return (
    fill("used", read(node.usage), read(of === "cpu" ? node.allocatable : node.capacity)) ??
    nodeReserved(node, of)
  )
}

/** What pods reserve of what is allocatable on a node. */
export function nodeReserved(node: NodeView, of: "cpu" | "memory"): Fill | undefined {
  const read = of === "cpu" ? millicoresOf : memoryOf
  return fill("reserved", read(node.requests), read(node.allocatable))
}

/** `Debian GNU/Linux 13 (trixie)` as `Debian 13`. */
export const systemName = (osImage: string) =>
  osImage
    .replace(/ GNU\/Linux/, "")
    .replace(/ \(.*\)$/, "")
    .trim()
