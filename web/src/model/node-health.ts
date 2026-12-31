// How full a node or a volume is. The thresholds and the judgement come from the server
// (`GET /cluster/nodes`: `thresholds`, each node's `issues`).
import type { Schemas } from "@/api/client"
import { memoryOf, millicoresOf } from "@/lib/amount"
import type { Health } from "@/model/service"

type NodeView = Schemas.NodeView
type DiskUsage = Schemas.DiskUsage
type Room = "cpu" | "memory" | "disk"

const share = (part: number | undefined, whole: number) =>
  whole > 0 && part !== undefined ? part / whole : undefined

export const diskShare = (disk: DiskUsage | null | undefined) =>
  disk ? share(disk.capacityBytes - disk.availableBytes, disk.capacityBytes) : undefined

/** A node's memory use over its capacity. The node's figure counts the system's processes,
 * which allocatable leaves out, so over allocatable it can pass 100% on a healthy node. */
export function memoryUsed(node: NodeView): number | undefined {
  return share(memoryOf(node.usage), memoryOf(node.capacity) ?? 0)
}

/** Whether the kubelet says the node is under memory pressure. */
export const memoryPressure = (node: NodeView) =>
  node.conditions.some((c) => c.type === "MemoryPressure" && c.status === "True")

/** From these shares on, a bar of a node takes the warning colour, then the severe one. A
 * reservation only keeps new pods away, so it is never severe. */
export function barLimits(
  thresholds: Schemas.NodeThresholds | undefined,
  room: Room,
  basis: Fill["basis"] = "used",
) {
  if (!thresholds) return { warning: Infinity, severe: Infinity }
  if (basis === "reserved") return { warning: thresholds.tight, severe: Infinity }
  return { warning: thresholds[room].warn, severe: thresholds[room].fail }
}

export function fillHealth(
  thresholds: Schemas.NodeThresholds | undefined,
  room: Room,
  fill: Fill,
): Health {
  const { warning, severe } = barLimits(thresholds, room, fill.basis)
  return fill.share >= severe ? "fail" : fill.share >= warning ? "warn" : "ok"
}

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
export function nodeFill(node: NodeView, of: Room): Fill | undefined {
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

/** A partial sum of requests would overstate the room left. */
export function unreserved(
  { whole, amount }: Pick<Fill, "whole" | "amount">,
  scan: Schemas.PodScan,
) {
  return scan === "complete" ? Math.max(0, whole - amount) : undefined
}

/** `Debian GNU/Linux 13 (trixie)` as `Debian 13`. */
export const systemName = (osImage: string) =>
  osImage
    .replace(/ GNU\/Linux/, "")
    .replace(/ \(.*\)$/, "")
    .trim()
