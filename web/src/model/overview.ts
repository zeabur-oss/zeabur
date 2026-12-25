// What a service's Overview says beside the server's diagnoses:
// whether a rollout gets a card of its own, and the warnings no diagnosis explains.
import type { Schemas } from "@/api/client"
import { isWarning, type Event } from "@/model/service"

type Diagnosis = Schemas.Diagnosis
type Rollout = Schemas.RolloutProgress

/** The event reasons each kind of diagnosis already explains, on the objects it names. */
const explains: Partial<Record<Diagnosis["kind"], readonly string[]>> = {
  imagePull: ["Failed", "BackOff", "ErrImagePull", "ImagePullBackOff", "InspectFailed"],
  crashLoop: ["BackOff", "Unhealthy", "Killing"],
  outOfMemory: ["BackOff", "Unhealthy", "Killing", "OOMKilling"],
  probeFailure: ["Unhealthy", "Killing", "BackOff"],
  runFailed: ["BackoffLimitExceeded", "DeadlineExceeded", "Failed", "BackOff"],
  unschedulable: ["FailedScheduling"],
  quotaBlocked: ["FailedCreate"],
  configMissing: ["FailedMount", "Failed"],
  podSecurity: ["FailedCreate", "Failed"],
  wrongPort: ["Unhealthy", "Killing", "BackOff"],
}

export function explainedBy(event: Event, diagnoses: Diagnosis[]): boolean {
  return diagnoses.some((d) => {
    if (d.evidence.some((o) => o.kind === "Event" && o.name === event.origin.name)) return true
    const about = event.regarding
    if (!about || !explains[d.kind]?.includes(event.reason)) return false
    if (about.kind === "Pod" && d.pods.includes(about.name)) return true
    return d.evidence.some((o) => o.kind === about.kind && o.name === about.name)
  })
}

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
  rollout: RolloutShown
  /** Warnings no diagnosis explains. */
  warnings: Event[]
}

export const overviewOf = (
  diagnoses: Diagnosis[],
  rollout: Rollout | undefined,
  events: Event[],
): Overview => ({
  rollout: rolloutShown(rollout, diagnoses),
  warnings: events.filter((e) => isWarning(e) && !explainedBy(e, diagnoses)),
})

const settled = (rollout: Rollout | undefined): rollout is undefined =>
  !rollout || rollout.status === "done" || rollout.desired === 0

const underway = (rollout: Rollout) =>
  rollout.revision != null && (rollout.old > 0 || rollout.updated < rollout.desired)

function lineLabel(rollout: Rollout): LineLabel {
  if (rollout.reason === "notReady") return "notReady"
  return rollout.status === "stuck" && rollout.workload.kind === "Deployment" ? "stuck" : "waits"
}

function rolloutShown(rollout: Rollout | undefined, diagnoses: Diagnosis[]): RolloutShown {
  if (settled(rollout)) return { as: "none" }
  // A build that failed holds back only its own image, not a release under way.
  if (diagnoses.every((d) => d.kind === "buildFailed")) return { as: "card" }
  // A replica crashing with no release under way is the diagnosis alone, not a stuck rollout.
  if (!underway(rollout)) return { as: "none" }
  return { as: "line", label: lineLabel(rollout) }
}
