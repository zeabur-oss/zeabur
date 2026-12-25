// When a container's usage or its last stop says its CPU or memory amounts need a look.
import type { Schemas } from "@/api/client"
import { parseAmount, type Dimension } from "@/lib/amount"
import { listItems } from "@/lib/status"
import type { Service } from "@/model/service"

/** Each container's usage in its busiest pod, by container name: cores and bytes. */
export function busiest(
  service: Pick<Service, "pods">,
  usage: Schemas.ProjectUsage | undefined,
): Map<string, { cpu: number; memory: number }> {
  const pods = new Set(service.pods.map((p) => p.name))
  const most = new Map<string, { cpu: number; memory: number }>()
  for (const pod of listItems(usage?.pods) ?? []) {
    if (!pods.has(pod.pod)) continue
    for (const c of pod.containers) {
      const before = most.get(c.name)
      most.set(c.name, {
        cpu: Math.max(before?.cpu ?? 0, c.cpuMillicores / 1000),
        memory: Math.max(before?.memory ?? 0, c.memoryBytes),
      })
    }
  }
  return most
}

/** By container name, the containers whose latest stop in some pod was `OOMKilled`, with when the
 * latest such stop was. A container that is stopped now (a run of a task) has its stop in
 * `terminated`, the one before in `lastTermination`. */
export function outOfMemory(service: Service): Map<string, { at?: string }> {
  const found = new Map<string, { at?: string }>()
  for (const status of service.pods.flatMap((p) => p.containerStatuses ?? [])) {
    const stop = status.terminated ?? status.lastTermination
    if (stop?.reason !== "OOMKilled") continue
    const at = stop.finishedAt ?? undefined
    const before = found.get(status.name)?.at
    found.set(status.name, { at: before && (!at || before > at) ? before : at })
  }
  return found
}

/** The usage (cores or bytes) when it is above the request as typed; `undefined` without a usage
 * or a readable request. */
export function aboveRequest(
  dimension: Dimension,
  request: string,
  usage: number | undefined,
): { request: number } | undefined {
  if (usage === undefined) return undefined
  const reserved = parseAmount(request, dimension)
  return reserved !== undefined && reserved > 0 && usage > reserved
    ? { request: reserved }
    : undefined
}

/** A container's four amounts as typed in the form. */
export interface TypedAmounts {
  cpuRequest: string
  memoryRequest: string
  cpuLimit: string
  memoryLimit: string
}

export interface RowWarnings {
  /** The busiest pod uses more than the container reserves. */
  aboveRequest?: { request: number; used: number }
  /** Memory only: the container last stopped because it went over its memory limit. */
  outOfMemory?: { at?: string }
}

/** What the busiest pod's usage and the container's last stop say about the CPU or the memory
 * amounts as typed; `undefined` when there is nothing to say. */
export function rowWarnings(
  dimension: Dimension,
  amounts: TypedAmounts | undefined,
  sample: { cpu: number; memory: number } | undefined,
  stopped: { at?: string } | undefined,
): RowWarnings | undefined {
  const cpu = dimension === "cpu"
  const used = sample && (cpu ? sample.cpu : sample.memory)
  const above =
    amounts && aboveRequest(dimension, cpu ? amounts.cpuRequest : amounts.memoryRequest, used)
  const found: RowWarnings = {
    aboveRequest: above && used !== undefined ? { ...above, used } : undefined,
    outOfMemory: cpu ? undefined : stopped,
  }
  return found.aboveRequest || found.outOfMemory ? found : undefined
}
