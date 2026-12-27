import type { Schemas } from "@/api/client"
import type { Skipped } from "@/model/managed"

interface Summary {
  lines: string[]
  incomplete?: boolean
  listsRemovals: boolean
  said: Schemas.WorkloadRef[]
}

const same = (a: Schemas.WorkloadRef, b: Schemas.WorkloadRef) =>
  a.kind === b.kind && a.name === b.name

type Expected = "quiet" | { workload: WorkloadRef; paths: string[] } | undefined

function warns(plan: Schemas.PlanResponse) {
  return (
    plan.risk.level === "high" ||
    plan.warnings.length > 0 ||
    plan.objects.some((o) => o.warnings?.length || o.conflicts?.length || o.owners.length)
  )
}

function unmentionedLoss(loss: Schemas.DataLoss, expected: Expected) {
  if (loss.kind !== "emptyDir" || !expected || expected === "quiet") return true
  if (!loss.workload || !same(loss.workload, expected.workload)) return true
  return !loss.mountPaths?.length || loss.mountPaths.some((path) => !expected.paths.includes(path))
}

function missingReplacement(plan: Schemas.PlanResponse) {
  const rolls = plan.preview.rollouts.filter((r) => r.actions.includes("roll"))
  return replaced(plan).some((w) => !rolls.some((r) => same(w, r.workload)))
}

function unexpectedReplacement(rollout: Schemas.Rollout, expected: Expected) {
  return (
    !expected ||
    expected === "quiet" ||
    !same(rollout.workload, expected.workload) ||
    (rollout.strategy != null && rollout.strategy !== "RollingUpdate")
  )
}

function unmentionedRollout(rollout: Schemas.Rollout, summary: Summary, expected: Expected) {
  const { actions, workload, downtime, replicas } = rollout
  if (downtime || actions.includes("stop") || replicas === 0) return true
  if (!summary.said.some((w) => same(w, workload))) return true
  return actions.includes("roll")
    ? unexpectedReplacement(rollout, expected)
    : actions.includes("pendingRestart")
}

/** Ask if the plan adds a consequence the draft did not explain. */
export function needsDraftReview(
  plan: Schemas.PlanResponse,
  summary: Summary,
  expected: Expected,
  skipped: readonly Skipped[] = [],
): boolean {
  if (!plan.preview || !plan.objects.length || skipped.length || warns(plan)) return true
  if (!summary.lines.length || summary.incomplete || summary.listsRemovals) return true
  return (
    plan.preview.dataLoss.some((loss) => unmentionedLoss(loss, expected)) ||
    missingReplacement(plan) ||
    plan.preview.rollouts.some((r) => unmentionedRollout(r, summary, expected))
  )
}

type WorkloadRef = Schemas.WorkloadRef
const workloadKinds = new Set(["Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob"])

/** A workload the plan creates starts its replicas; it replaces none. */
const created = (o: Schemas.Plan["objects"][number]) =>
  o.write.type === "create" || (o.write.type === "apply" && o.before == null)

export function replaced(plan: Pick<Schemas.Plan, "objects">): WorkloadRef[] {
  return plan.objects
    .filter(
      (o) =>
        workloadKinds.has(o.target.kind) &&
        !created(o) &&
        o.changes.some((c) => c.path === "spec.template" || c.path.startsWith("spec.template.")),
    )
    .map((o) => ({
      kind: o.target.kind as WorkloadRef["kind"],
      name: o.target.name,
    }))
}
