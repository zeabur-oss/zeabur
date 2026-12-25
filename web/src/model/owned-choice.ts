// The objects a service's deletion offers to take with it, and the person's choice of them.
import type { Schemas } from "@/api/client"

type Change = Schemas.Change
type ObjectName = Schemas.ObjectName
type Warning = Schemas.PlanWarning

export interface Offered {
  object: ObjectName
  selected: boolean
}

const workloadResources = new Set([
  "apps/deployments",
  "apps/statefulsets",
  "apps/daemonsets",
  "batch/cronjobs",
  "batch/jobs",
])

/** The change that deletes a workload with what only it uses, if the changes have one. */
function serviceDeletion(changes: Change[]) {
  return changes.find(
    (c): c is Extract<Change, { op: "delete" }> =>
      c.op === "delete" &&
      c.owned === true &&
      workloadResources.has(`${c.resource.group}/${c.resource.resource}`),
  )
}

const order = [
  "Ingress",
  "HTTPRoute",
  "Service",
  "Build",
  "ConfigMap",
  "Secret",
  "NetworkPolicy",
  "PersistentVolumeClaim",
]

const rank = (o: ObjectName) => {
  const at = order.indexOf(o.kind)
  return at === -1 ? order.length : at
}

/** What the plan offers to delete with the service, in a fixed order whatever is selected:
 * what it deletes with it, and what stays only because it was not chosen. */
export function offeredOf(
  changes: Change[],
  plan: { warnings: Warning[] } | undefined,
): Offered[] | undefined {
  const deletion = serviceDeletion(changes)
  if (!deletion || !plan) return undefined
  const offered: Offered[] = plan.warnings.flatMap((w): Offered[] => {
    if (w.type === "deletesOwned" && w.target.name === deletion.name)
      return w.objects.map((object) => ({ object, selected: true }))
    // A chosen certificate Secret stays while its Ingress does; it is still the person's choice.
    if (w.type === "stays" && (w.reason === "notSelected" || w.reason === "usedByRoute"))
      return [{ object: w.object, selected: false }]
    return []
  })
  if (offered.length === 0) return undefined
  return offered.sort(
    (a, b) => rank(a.object) - rank(b.object) || a.object.name.localeCompare(b.object.name),
  )
}

/** `offered` with exactly `chosen` selected, or as the plan selects them without a choice. */
export function asChosen(
  offered: Offered[] | undefined,
  chosen: ObjectName[] | undefined,
): Offered[] | undefined {
  if (!offered || !chosen) return offered
  return offered.map(({ object }) => ({
    object,
    selected: chosen.some((c) => c.kind === object.kind && c.name === object.name),
  }))
}

/** The changes with the service's deletion taking exactly `chosen`. */
export function withChosen(changes: Change[], chosen: ObjectName[]): Change[] {
  const deletion = serviceDeletion(changes)
  return changes.map((c) => (c === deletion ? { ...c, with: chosen } : c))
}

/** `offered` with `object` selected or not. */
export function toggled(offered: Offered[], object: ObjectName, selected: boolean): ObjectName[] {
  return offered.flatMap((o) => {
    const same = o.object.kind === object.kind && o.object.name === object.name
    return (same ? selected : o.selected) ? [o.object] : []
  })
}

/** `warnings` but those `offeredOf` lists: the person chooses those objects in a list instead. */
export function withoutOffered(warnings: Warning[]): Warning[] {
  return warnings.filter(
    (w) => w.type !== "deletesOwned" && !(w.type === "stays" && w.reason === "notSelected"),
  )
}
