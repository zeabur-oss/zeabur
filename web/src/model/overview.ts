// What a service's Overview says, each cause once: the diagnoses that are causes, the addresses
// that wait on them, whether a rollout gets a card of its own, and the warnings no diagnosis explains.
import type { Schemas } from "@/api/client"
import { isWarning, type Event } from "@/model/service"

type Diagnosis = Schemas.Diagnosis
type Rollout = Schemas.RolloutProgress
type Route = Schemas.RouteTraceView

/** A diagnosis that only follows from another one: no ready replica, because none starts. */
const isConsequence = (d: Diagnosis) =>
  d.kind === "unreachable" && d.cause.key.endsWith(".noReadyEndpoints")

/** The event reasons each kind of diagnosis already explains, on the objects it names. */
const explains: Record<Diagnosis["kind"], readonly string[]> = {
  imagePull: ["Failed", "BackOff", "ErrImagePull", "ImagePullBackOff", "InspectFailed"],
  crashLoop: ["BackOff", "Unhealthy", "Killing"],
  outOfMemory: ["BackOff", "Unhealthy", "Killing", "OOMKilling"],
  probeFailure: ["Unhealthy", "Killing", "BackOff"],
  runFailed: ["BackoffLimitExceeded", "DeadlineExceeded", "Failed", "BackOff"],
  unschedulable: ["FailedScheduling"],
  quotaBlocked: ["FailedCreate"],
  configMissing: ["FailedMount", "Failed"],
  podSecurity: ["FailedCreate", "Failed"],
  unreachable: [],
  unexplained: [],
}

export function explainedBy(event: Event, diagnoses: Diagnosis[]): boolean {
  return diagnoses.some((d) => {
    if (d.evidence.some((o) => o.kind === "Event" && o.name === event.origin.name)) return true
    const about = event.regarding
    if (!about || !explains[d.kind].includes(event.reason)) return false
    if (about.kind === "Pod" && d.pods.includes(about.name)) return true
    return d.evidence.some((o) => o.kind === about.kind && o.name === about.name)
  })
}

/** Why an address can't be reached when the hop that fails is only the replicas' readiness. */
type Waiting = "cause" | "stopped" | "noReplica"

type LineLabel = "waits" | "stuck" | "notReady"

type RolloutShown =
  | { as: "none" }
  | { as: "card" }
  /**
   * A line in the cause's card: the release waits on it, a Deployment's is stuck when it never
   * will, and a StatefulSet or DaemonSet has a replica not ready for ten minutes.
   */
  | { as: "line"; label: LineLabel }

export interface Overview {
  /** The diagnoses to show, causes only. */
  causes: Diagnosis[]
  /** Addresses whose only failing hop is that no replica is ready, and why that is. */
  waiting: Map<string, Waiting>
  rollout: RolloutShown
  /** Warnings no diagnosis explains. */
  warnings: Event[]
}

/** Whether the first hop that fails on the way to `route` is the replicas' readiness. */
const stopsAtReady = (route: Route) =>
  route.status === "failed" && route.hops.find((h) => h.status === "failed")?.step === "ready"

/** No ready replica answers nothing, whatever a check from outside says. */
function markNoReplica(
  waiting: Map<string, Waiting>,
  routes: Route[],
  replicas?: { desired: number; ready: number } | null,
) {
  if ((replicas?.desired ?? 0) === 0 || replicas?.ready !== 0) return
  for (const route of routes)
    if (route.status !== "failed" && !waiting.has(route.address))
      waiting.set(route.address, "noReplica")
}

export function overviewOf(
  service: {
    diagnoses?: Diagnosis[] | null
    /** Scaled to zero: no replica is meant to run. */
    stopped: boolean
    /** Replicas wanted and ready, when the service has them. */
    replicas?: { desired: number; ready: number } | null
  },
  rollout: Rollout | undefined,
  routes: Route[],
  events: Event[],
): Overview {
  const diagnoses = service.diagnoses ?? []
  const hasCause = diagnoses.some((d) => !isConsequence(d))
  const causes = hasCause ? diagnoses.filter((d) => !isConsequence(d)) : diagnoses
  const known: Waiting | undefined =
    causes.length > 0 ? "cause" : service.stopped ? "stopped" : undefined
  const waiting = new Map<string, Waiting>()
  if (known) for (const route of routes) if (stopsAtReady(route)) waiting.set(route.address, known)
  markNoReplica(waiting, routes, service.replicas)
  return {
    causes,
    waiting,
    rollout: rolloutShown(rollout, causes),
    warnings: events.filter((e) => isWarning(e) && !explainedBy(e, diagnoses)),
  }
}

const settled = (rollout: Rollout | undefined): rollout is undefined =>
  !rollout || rollout.status === "done" || rollout.desired === 0

const underway = (rollout: Rollout) =>
  rollout.revision != null && (rollout.old > 0 || rollout.updated < rollout.desired)

function lineLabel(rollout: Rollout): LineLabel {
  if (rollout.reason === "notReady") return "notReady"
  return rollout.status === "stuck" && rollout.workload.kind === "Deployment" ? "stuck" : "waits"
}

function rolloutShown(rollout: Rollout | undefined, causes: Diagnosis[]): RolloutShown {
  if (settled(rollout)) return { as: "none" }
  if (causes.length === 0) return { as: "card" }
  // A replica crashing with no release under way is the diagnosis alone, not a stuck rollout.
  if (!underway(rollout)) return { as: "none" }
  return { as: "line", label: lineLabel(rollout) }
}

/** Plain words for the event reasons people meet most; the reason itself stays beside them. */
const eventWords = {
  BackOff: "retrying",
  Unhealthy: "checkFailed",
  Killing: "stopping",
  Failed: "failed",
  FailedScheduling: "noRoom",
  FailedMount: "mountFailed",
  FailedCreate: "createFailed",
  BackoffLimitExceeded: "gaveUp",
  Evicted: "evicted",
  OOMKilling: "outOfMemory",
} as const

export type EventWord = (typeof eventWords)[keyof typeof eventWords]

export const eventWord = (reason: string | undefined): EventWord | undefined =>
  reason && Object.hasOwn(eventWords, reason)
    ? eventWords[reason as keyof typeof eventWords]
    : undefined

type Gap = Schemas.Gap

/** A project's suggestions: each gap on its own, and one row for every service without a traffic check. */
export type Suggestion =
  | { as: "gap"; gap: Gap }
  | { as: "unchecked"; services: { kind: string; name: string }[] }

const uncheckedKeys = new Set(["gap.healthChecks.none", "gap.healthChecks.livenessOnly"])

/** The same advice for many services reads as one low-priority row, after the others. */
export function suggestionsOf(gaps: Gap[]): Suggestion[] {
  const rows: Suggestion[] = []
  const unchecked = new Map<string, { kind: string; name: string }>()
  for (const gap of gaps) {
    if (uncheckedKeys.has(gap.message.key)) {
      const { kind, name } = gap.subject
      unchecked.set(`${kind}/${name}`, { kind, name })
    } else rows.push({ as: "gap", gap })
  }
  if (unchecked.size > 0) rows.push({ as: "unchecked", services: [...unchecked.values()] })
  return rows
}

/** The warnings about one object on the map, a workload or a database, by its kind and name. */
export const warningsAbout = (gaps: Gap[], object: { kind: string; name: string }): Gap[] =>
  gaps.filter(
    (gap) =>
      gap.severity === "warning" &&
      gap.subject.kind === object.kind &&
      gap.subject.name === object.name,
  )
