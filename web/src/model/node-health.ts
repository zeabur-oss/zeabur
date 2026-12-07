// How full a node or a volume is. The thresholds and the judgement come from the server
// (`GET /cluster/nodes`: `thresholds`, each node's `issues`).
import type { Schemas } from "@/api/client"
import type { Health } from "@/model/service"
import { memoryOf } from "@/lib/amount"

type NodeView = Schemas.NodeView
type DiskUsage = Schemas.DiskUsage

export const share = (part: number | undefined, whole: number) =>
  whole > 0 && part !== undefined ? part / whole : undefined

export function fillHealth(ratio: number | undefined, { warn, fail }: Schemas.Threshold): Health {
  if (ratio === undefined) return "ok"
  return ratio >= fail ? "fail" : ratio >= warn ? "warn" : "ok"
}

export const diskShare = (disk: DiskUsage | null | undefined) =>
  disk ? share(disk.capacityBytes - disk.availableBytes, disk.capacityBytes) : undefined

export function memoryUsed(node: NodeView): number | undefined {
  return share(memoryOf(node.usage), memoryOf(node.allocatable) ?? 0)
}

/** The parts of a node's memory, in this order: the system, Zeabur's components, the services
 * and what is free. They add up to its capacity. */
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
