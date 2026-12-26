// What a service's Overview says beside the server's diagnoses: the addresses that wait on them,
// and whether a rollout gets a line of its own.
import type { Schemas } from "@/api/client"

type Diagnosis = Schemas.Diagnosis
type Rollout = Schemas.RolloutProgress
type Route = Schemas.RouteTraceView

/** Why an address can't be reached when the hop that fails is only the replicas' readiness. */
type Waiting = "cause" | "stopped" | "noReplica"

type LineLabel = "waits" | "stuck" | "notReady"

type RolloutShown =
  | { as: "none" }
  | { as: "card" }
  /**
   * A line in the first diagnosis's card: the release waits on it, a Deployment's is stuck when it never
   * will, and a StatefulSet or DaemonSet has a replica not ready for ten minutes.
   */
  | { as: "line"; label: LineLabel }

export interface Overview {
  /** Addresses whose only failing hop is that no replica is ready, and why that is. */
  waiting: Map<string, Waiting>
  rollout: RolloutShown
}

/** Whether the first hop that fails on the way to `route` is the replicas' readiness. */
export const stopsAtReady = (route: Pick<Route, "status" | "hops">) =>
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
): Overview {
  const diagnoses = service.diagnoses ?? []
  const known: Waiting | undefined =
    diagnoses.length > 0 ? "cause" : service.stopped ? "stopped" : undefined
  const waiting = new Map<string, Waiting>()
  if (known) for (const route of routes) if (stopsAtReady(route)) waiting.set(route.address, known)
  markNoReplica(waiting, routes, service.replicas)
  return {
    waiting,
    rollout: rolloutShown(rollout, diagnoses),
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

/** What the page says of a rollout, by what is wrong with the service. */
export function rolloutShown(rollout: Rollout | undefined, diagnoses: Diagnosis[]): RolloutShown {
  if (settled(rollout)) return { as: "none" }
  // A build that failed holds back only its own image, not a release under way.
  if (diagnoses.every((d) => d.kind === "buildFailed")) return { as: "card" }
  // A replica crashing with no release under way is the diagnosis alone, not a stuck rollout.
  if (!underway(rollout)) return { as: "none" }
  return { as: "line", label: lineLabel(rollout) }
}
