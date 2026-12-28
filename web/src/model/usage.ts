// What a service's pods use, against what they request and are limited to: live usage from
// `GET /projects/{p}/usage` (metrics-server) and history from `.../metrics` (the metrics store).
// Requests and limits come from the pod template. Over its memory limit a container is
// OOM-killed; over its CPU limit it is throttled, slower but not restarted [k8s-resources]. Under
// node memory pressure, pods using more than they request are evicted first [k8s-eviction].
//
// [k8s-resources]: https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/
// [k8s-eviction]: https://kubernetes.io/docs/concepts/scheduling-eviction/node-pressure-eviction/
import { rules } from "@/api/rules"
import type { Schemas } from "@/api/client"
import type { Pod, Service } from "@/model/service"
import { memoryOf, millicoresOf, parseQuantity } from "@/lib/amount"
import { listItems, providerState, unreadError, type ProviderState } from "@/lib/status"

export type ProjectUsage = Schemas.ProjectUsage
export type ServiceMetrics = Schemas.ServiceMetrics
/** One pod's values, one per time of the range; `null` where it had no sample. */
export interface Series {
  pod: string
  values: (number | null)[]
}

export const ranges = [
  "1h",
  "6h",
  "24h",
  "7d",
] as const satisfies readonly Schemas.PrometheusRange[]
export type Range = (typeof ranges)[number]

export const splits = ["replica", "total"] as const
export type Split = (typeof splits)[number]

/** The services whose pods run on and so have usage: not CronJobs and Jobs, whose pods come and
 * go between samples. */
export const hasUsage = (service: Service) => service.kind !== "CronJob" && service.kind !== "Job"

export interface Amount {
  cpu?: number
  memory?: number
}

/** What one pod of the template requests (the containers' sum, of those that set one) and is
 * limited to (known only when every container sets one). Init containers are left out. */
export function templateAmounts(service: Service): { requests: Amount; limits: Amount } {
  const containers = service.containers.filter((c) => !c.init)
  const all = (pick: (c: (typeof containers)[number]) => number | undefined) => {
    let total = 0
    for (const c of containers) {
      const value = pick(c)
      if (value === undefined) return undefined
      total += value
    }
    return containers.length > 0 ? total : undefined
  }
  const some = (pick: (c: (typeof containers)[number]) => number | undefined) => {
    const values = containers.map(pick).filter((v): v is number => v !== undefined)
    return values.length > 0 ? values.reduce((a, b) => a + b, 0) : undefined
  }
  return {
    requests: {
      cpu: some((c) => millicoresOf(c.resources?.requests)),
      memory: some((c) => memoryOf(c.resources?.requests)),
    },
    limits: {
      cpu: all((c) => millicoresOf(c.resources?.limits)),
      memory: all((c) => memoryOf(c.resources?.limits)),
    },
  }
}

// ---------------------------------------------------------------------------------------------
// Live usage

/** A pod of the service and its sample; no sample while metrics-server has none (it measures
 * running containers only, and a new pod after two scrapes). */
export interface Measured {
  pod: Pod
  cpu?: number
  memory?: number
}

export function measured(service: Pick<Service, "pods">, usage?: ProjectUsage): Measured[] {
  const byName = new Map((listItems(usage?.pods) ?? []).map((p) => [p.pod, p]))
  return service.pods.map((pod) => {
    const sample = byName.get(pod.name)
    return sample ? { pod, cpu: sample.cpuMillicores, memory: sample.memoryBytes } : { pod }
  })
}

/** The sum over the pods that were measured; empty when none was. */
export function sumUsage(rows: Measured[]): Amount & { pods: number } {
  const sampled = rows.filter((r) => r.cpu !== undefined)
  if (sampled.length === 0) return { pods: 0 }
  return {
    cpu: sampled.reduce((a, r) => a + (r.cpu ?? 0), 0),
    memory: sampled.reduce((a, r) => a + (r.memory ?? 0), 0),
    pods: sampled.length,
  }
}

/** Whether a replica's memory is so close to its limit that a little more ends it. */
export const nearLimit = (used?: number, limit?: number): boolean =>
  used !== undefined &&
  limit !== undefined &&
  limit > 0 &&
  used * 100 >= limit * rules["NodeServices.nearLimitPercent"].default

export type Note =
  | { kind: "oom"; at?: string }
  | { kind: "memory-over-request" }
  | { kind: "no-sample" }

/** Whether a container of the pod last stopped `OOMKilled`, over its memory limit, as the kubelet
 * reports it, with when the latest such stop was. A container's last stop is its current run's
 * when that has ended, else its previous run's. */
export function outOfMemory(pod: Pod): { at?: string } | undefined {
  let found: { at?: string } | undefined
  for (const status of pod.containerStatuses ?? []) {
    const stop = status.terminated ?? status.lastTermination
    if (stop?.reason !== "OOMKilled") continue
    const at = stop.finishedAt ?? undefined
    if (!found || (at && (!found.at || at > found.at))) found = { at }
  }
  return found
}

/** What to say about one pod, worst first. */
export function notesFor(row: Measured, requests: Amount, limits: Amount): Note[] {
  const notes: Note[] = []
  const oom = outOfMemory(row.pod)
  if (oom) notes.push({ kind: "oom", ...oom })
  if (row.memory === undefined) {
    notes.push({ kind: "no-sample" })
    return notes
  }
  if (!limits.memory && requests.memory && row.memory > requests.memory)
    notes.push({ kind: "memory-over-request" })
  return notes
}

/** A usage bar: the share of the room it fills, where the request sits, and its tone. Without a
 * limit the room is a quarter over the larger of use and request. */
export function usageBar({
  used,
  request,
  limit,
}: {
  used?: number
  request?: number
  limit?: number
}): { share?: number; mark?: number; tone: "over" | "ok" } {
  const room = limit ?? Math.max(request ?? 0, used ?? 0) * 1.25
  const share = used !== undefined && room > 0 ? used / room : undefined
  const mark = request !== undefined && room > 0 ? request / room : undefined
  if (request && used !== undefined && used > request) return { share, mark, tone: "over" }
  return { share, mark, tone: "ok" }
}

// ---------------------------------------------------------------------------------------------
// History

const RANGE_SECONDS: Record<Schemas.PrometheusRange, number> = {
  "1h": 3_600,
  "6h": 21_600,
  "24h": 86_400,
  "7d": 604_800,
}

/** The range's times (Unix seconds, oldest first), and where a sample's time is among them. */
export function timesOf({ end, range, step }: Pick<ServiceMetrics, "end" | "range" | "step">) {
  const last = Math.floor(Date.parse(end) / 1000)
  const start = last - RANGE_SECONDS[range]
  const times: number[] = []
  for (let time = start; time <= last; time += step) times.push(time)
  const indexOf = (timestamp: string) => {
    const at = Math.round((Date.parse(timestamp) / 1000 - start) / step)
    return at >= 0 && at < times.length ? at : undefined
  }
  return { times, indexOf }
}

/** The range's times (Unix seconds, oldest first), and CPU (millicores) and memory (bytes) per
 * pod on them, from the samples. A pod is in a list when it has a sample of it. */
export function seriesOf(metrics: ServiceMetrics): {
  times: number[]
  cpu: Series[]
  memory: Series[]
} {
  const { times, indexOf } = timesOf(metrics)
  const cpu = new Map<string, (number | null)[]>()
  const memory = new Map<string, (number | null)[]>()
  const put = (into: Map<string, (number | null)[]>, pod: string, at: number, value?: number) => {
    if (value === undefined) return
    const values = into.get(pod) ?? times.map(() => null)
    values[at] = value
    into.set(pod, values)
  }
  for (const item of listItems(metrics.samples) ?? []) {
    const at = indexOf(item.timestamp)
    if (at === undefined) continue
    const nanocores = item.usage.cpu === undefined ? undefined : parseQuantity(item.usage.cpu, -9)
    const bytes = item.usage.memory === undefined ? undefined : parseQuantity(item.usage.memory)
    put(cpu, item.metadata.name, at, nanocores === undefined ? undefined : nanocores / 1e6)
    put(memory, item.metadata.name, at, bytes)
  }
  const listed = (by: Map<string, (number | null)[]>) =>
    [...by].map(([pod, values]) => ({ pod, values })).sort((a, b) => a.pod.localeCompare(b.pod))
  return { times, cpu: listed(cpu), memory: listed(memory) }
}

/** The sum of every series at each time; `null` where none has a value. */
export function total(series: Series[]): Series {
  const length = series[0]?.values.length ?? 0
  const values: (number | null)[] = []
  for (let i = 0; i < length; i++) {
    let sum: number | null = null
    for (const s of series) {
      const v = s.values[i]
      if (v !== null && v !== undefined) sum = (sum ?? 0) + v
    }
    values.push(sum)
  }
  return { pod: "total", values }
}

/** How many pods had a value at the last time with any: what a per-pod request or limit is
 * multiplied by in the total. */
export function podsAtEnd(series: Series[]): number {
  const length = series[0]?.values.length ?? 0
  for (let i = length - 1; i >= 0; i--) {
    const count = series.filter((s) => s.values[i] !== null && s.values[i] !== undefined).length
    if (count > 0) return count
  }
  return 0
}

/** What the pods could use together at the sample `at`, else at the latest, each up to `limit`. */
export const limitAt = (series: Series[], limit: number, at?: number): number =>
  (at === undefined ? undefined : limitOver(series, limit)[at]) ??
  limit * Math.max(podsAtEnd(series), 1)

/** What the pods that had a value at each time could use together, each up to `limit`. */
export const limitOver = (series: Series[], limit: number): (number | null)[] =>
  (series[0]?.values ?? []).map((_, i) => {
    const pods = series.filter((s) => s.values[i] !== null && s.values[i] !== undefined).length
    return pods > 0 ? pods * limit : null
  })

/** Whether the store holds any value for these series. */
export const hasValues = (series: Series[]) =>
  series.some((s) => s.values.some((v) => v !== null && v !== undefined))

/** `empty`: the store answered and holds nothing for the service in the range. */
export type HistoryState = ProviderState | "loading" | "empty" | "disabled"

/** What the last read of live usage says; undefined until there was one. */
export function usageState(read: {
  data?: ProjectUsage
  isError: boolean
}): ProviderState | undefined {
  if (read.isError) return "failed"
  return read.data && providerState(unreadError(read.data.pods))
}

export function historyState(
  history: ServiceMetrics | undefined,
  requestFailed: boolean,
): HistoryState {
  if (!history) return requestFailed ? "failed" : "loading"
  if (history.historyUnavailable === "disabled-by-admin") return "disabled"
  const state = providerState(unreadError(history.samples))
  if (state !== "installed") return state
  return listItems(history.samples)?.length ? "installed" : "empty"
}

/** The pods of a history that no longer exist (a rollout replaced them). */
export const replaced = (memory: Series[], service: Service): Set<string> => {
  const now = new Set(service.pods.map((p) => p.name))
  return new Set(memory.map((s) => s.pod).filter((pod) => !now.has(pod)))
}

/** The colours of `series`, in order: current pods take the theme's chart colours in turn (the
 * same pod keeps its colour as long as the list does), replaced pods share the grey. */
export function colours(series: Series[], gone: Set<string>): string[] {
  let next = 0
  return series.map((s) =>
    gone.has(s.pod) ? "var(--chart-5)" : `var(--chart-${(next++ % 4) + 1})`,
  )
}

/** A service's live total and whether a replica last stopped `OOMKilled`, for the project's
 * services table; nothing when no replica was measured. */
export function serviceUsage(
  service: Service,
  usage?: ProjectUsage,
): (Amount & { pods: number; outOfMemory: boolean }) | undefined {
  if (!hasUsage(service) || !listItems(usage?.pods)) return undefined
  const sum = sumUsage(measured(service, usage))
  if (sum.pods === 0) return undefined
  return { ...sum, outOfMemory: service.pods.some((pod) => outOfMemory(pod) !== undefined) }
}

/** The product behind a store's address (`namespace/service:port`), or its service when the name
 * does not tell. */
export function storeName(address: string): string {
  const service = address.replace(/^.*\//, "").replace(/:\d+$/, "")
  if (/^vm(single|select|auth|cluster)|victoria-?metrics/i.test(service)) return "VictoriaMetrics"
  return /prometheus/i.test(service) ? "Prometheus" : service
}
