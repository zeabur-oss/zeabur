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

/** Ask if the plan adds a consequence the draft did not explain. */
export function needsDraftReview(
  plan: Schemas.PlanResponse,
  summary: Summary,
  expected: "quiet" | { workload: Schemas.WorkloadRef; paths: string[] } | undefined,
  skipped: readonly Skipped[] = [],
): boolean {
  const { preview, objects } = plan
  if (plan.risk.level === "high" || plan.warnings.length || skipped.length) return true
  if (!summary.lines.length || summary.incomplete || summary.listsRemovals) return true
  if (!preview || !objects.length) return true
  for (const loss of preview.dataLoss) {
    if (loss.kind !== "emptyDir" || !expected || expected === "quiet") return true
    if (!loss.workload || !same(loss.workload, expected.workload)) return true
    if (!loss.mountPaths?.length || loss.mountPaths.some((path) => !expected.paths.includes(path)))
      return true
  }
  if (objects.some((o) => o.warnings?.length || o.conflicts?.length || o.owners.length)) return true
  const rolls = preview.rollouts.filter((r) => r.actions.includes("roll"))
  if (replaced(plan).some((w) => !rolls.some((r) => same(w, r.workload)))) return true
  return preview.rollouts.some((r) => {
    if (r.downtime || r.actions.includes("stop") || r.replicas === 0) return true
    if (!summary.said.some((w) => same(w, r.workload))) return true
    if (!r.actions.includes("roll")) return r.actions.includes("pendingRestart")
    return (
      !expected ||
      expected === "quiet" ||
      !same(r.workload, expected.workload) ||
      (r.strategy != null && r.strategy !== "RollingUpdate")
    )
  })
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
