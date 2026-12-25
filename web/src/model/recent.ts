// What the cluster and the metrics store still know of a service's recent past, for the one time
// axis on its Overview: deployments, restarts, memory and CPU.
import type { Schemas } from "@/api/client"
import { listItems } from "@/lib/status"
import { failedBefore, lastStop, type Health, type Pod, type Service } from "@/model/service"
import type { ServiceMetrics } from "@/model/usage"

type Release = Schemas.WorkloadRelease

export const recentRanges = ["1h", "24h", "7d"] as const
export type RecentRange = (typeof recentRanges)[number]

/** Unix seconds. */
export interface Span {
  from: number
  to: number
}

const seconds = (iso: string) => Math.floor(Date.parse(iso) / 1000)

/** Where a time lies on the axis, from 0 to 1. */
export const placeOf = ({ from, to }: Span, at: number) => (at - from) / (to - from)

export interface Dated {
  release: Release
  /** Unix seconds. */
  at: number
}

/**
 * The deployments whose time is known, newest first. One that went back to an earlier version
 * keeps the time that version was first used, and the cluster does not record when it came back.
 */
export function datedReleases(newestFirst: Release[]): Dated[] {
  return newestFirst.flatMap((release, i) => {
    const before = newestFirst[i + 1]
    if (!release.createdAt || release.earlierRevisions?.length) return []
    if (before?.createdAt && before.createdAt > release.createdAt) return []
    return [{ release, at: seconds(release.createdAt) }]
  })
}

/** The newest deployment that went back to an earlier version, when it is the one in use. */
export const wentBack = (newestFirst: Release[]): Release | undefined => {
  const current = newestFirst.find((r) => r.current)
  if (!current) return undefined
  return datedReleases(newestFirst).some((d) => d.release === current) ? undefined : current
}

/** The time a history begins, when that is later than the axis does. */
export const startsLate = ({ from, to }: Span, since: string | null | undefined, slack = 0) => {
  if (!since) return undefined
  const at = seconds(since)
  return at > from + slack && at <= to ? since : undefined
}

/** How long after a workload is made its first measurement may take. */
const FIRST_SAMPLE = 15 * 60

/** The time the store's measurements begin, when that is later than the axis does and than the
 * workload was made. */
export function samplesSince(
  span: Span,
  { samples, step }: Pick<ServiceMetrics, "samples" | "step">,
  created?: string | null,
): string | undefined {
  const first = (listItems(samples) ?? [])
    .map((sample) => sample.timestamp)
    .reduce<string | undefined>((a, b) => (a === undefined || b < a ? b : a), undefined)
  const slack = Math.max(2 * step, FIRST_SAMPLE)
  if (first && created && seconds(first) <= seconds(created) + slack) return undefined
  return startsLate(span, first, 2 * step)
}

export interface Stop {
  pod: string
  container: string
  at: string
  exitCode: number
  outOfMemory: boolean
  /** How often the container has started again in all; the cluster keeps only its last stop. */
  restarts: number
}

/** The last stop of every container that has started again, newest first. */
export const lastStops = (pods: Pod[]): Stop[] =>
  pods
    .flatMap((pod) =>
      (pod.containerStatuses ?? []).flatMap((c) => {
        const last = c.lastTermination
        if (!last?.finishedAt || c.restarts === 0) return []
        return [
          {
            pod: pod.name,
            container: c.name,
            at: last.finishedAt,
            exitCode: last.exitCode,
            outOfMemory: last.reason === "OOMKilled",
            restarts: c.restarts,
          },
        ]
      }),
    )
    .toSorted((a, b) => b.at.localeCompare(a.at))

/** What dates a service's state: its last stop when it fails, how long a replica that never ran
 * has waited, else when its newest replica started. */
export function sinceOf(service: {
  pods: Pod[]
  status: { health: Health }
}): { as: "stopped" | "waiting" | "started"; at: string } | undefined {
  const { health } = service.status
  const failing = health === "fail" || health === "warn"
  if (failing) {
    const stopped = service.pods
      .flatMap((pod) => lastStop(pod)?.finished ?? [])
      .toSorted()
      .at(-1)
    if (stopped) return { as: "stopped", at: stopped }
  }
  const settled = health === "ok" || health === "idle"
  const unready = service.pods.filter((pod) => !pod.ready)
  const newest = (settled || (failing && unready.length === 0) ? service.pods : unready)
    .filter((pod) => pod.createdAt)
    .toSorted((a, b) => (a.createdAt ?? "").localeCompare(b.createdAt ?? ""))
    .at(-1)
  if (!newest?.createdAt) return undefined
  const ran = (newest.containerStatuses ?? []).some((c) => !c.init && !c.waiting)
  return { as: ran || settled ? "started" : "waiting", at: newest.createdAt }
}

/** The run of a failing service to read the last lines of: a replica the cause names first, and
 * the run before the restart when the error is in that one. `stop` changes when it stops
 * again. */
export function failedRunOf(
  service: Pick<Service, "pods" | "status" | "diagnoses">,
): { pod: string; container: string; previous: boolean; stop: string } | undefined {
  if (service.status.health !== "fail") return undefined
  const named = new Set((service.diagnoses ?? []).flatMap((d) => d.pods))
  const blamed = new Set((service.diagnoses ?? []).map((d) => d.container))
  const pods = [
    ...service.pods.filter((pod) => named.has(pod.name)),
    ...service.pods.filter((pod) => !named.has(pod.name) && !pod.ready),
  ]
  for (const pod of pods) {
    const containers = pod.containerStatuses ?? []
    // An init container that ended well stays terminated beside the one that fails.
    const before = (c: Schemas.ContainerStatusSummary) =>
      Boolean(c.waiting && c.lastTermination) || failedBefore(pod, c.name)
    const stopped = containers.filter((c) =>
      c.terminated ? !(c.init && c.terminated.exitCode === 0) : before(c),
    )
    const container =
      stopped.find((c) => blamed.has(c.name)) ??
      stopped[0] ??
      containers.find((c) => !c.init && !c.waiting)
    if (container)
      return {
        pod: pod.name,
        container: container.name,
        previous: before(container),
        stop: `${container.restarts} ${container.terminated?.finishedAt ?? ""}`,
      }
  }
  return undefined
}

/** The StatefulSet whose replicas are named like this pod, `orders` for `orders-1`: what the
 * metrics store is asked for. An operator that runs pods itself names them the same way. */
export function statefulSetOf(pod?: string): { kind: "StatefulSet"; name: string } | undefined {
  const name = pod?.match(/^(.+)-\d+$/)?.[1]
  return name ? { kind: "StatefulSet", name } : undefined
}
