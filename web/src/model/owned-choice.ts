// The objects a deletion offers to take with a service, a database or a store, and the person's
// choice of them.
import type { Schemas } from "@/api/client"

type Change = Schemas.Change
type ObjectName = Schemas.ObjectName
type Warning = Schemas.PlanWarning

export interface Offered {
  object: ObjectName
  selected: boolean
  repositoryOnly?: boolean
}

const workloadResources = new Set([
  "apps/deployments",
  "apps/statefulsets",
  "apps/daemonsets",
  "batch/cronjobs",
  "batch/jobs",
])

type Deletion = Extract<Change, { op: "delete" }>

/** The change that deletes a service, a database or a store with what is its own, if the changes
 * have one. */
const ownedDeletion = (changes: Change[]) =>
  changes.find((c): c is Deletion => c.op === "delete" && c.owned === true)

const ofWorkload = ({ resource }: Deletion) =>
  workloadResources.has(`${resource.group}/${resource.resource}`)

/** Whether the changes delete a service, not a database or a store. */
export function deletesService(changes: Change[]): boolean {
  const deletion = ownedDeletion(changes)
  return deletion !== undefined && ofWorkload(deletion)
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

/** Why an object stays though the person may choose it. A chosen certificate Secret stays while its
 * Ingress does; it is still the person's choice. */
const choosable: string[] = ["notSelected", "usedByRoute", "repositoryOnly"]

/** What the plan offers to delete with the service, in a fixed order whatever is selected:
 * what it deletes with it, and what stays only because it was not chosen. A database or a store
 * offers only disks. */
export function offeredOf(
  changes: Change[],
  plan: { warnings: Warning[] } | undefined,
): Offered[] | undefined {
  const deletion = ownedDeletion(changes)
  if (!deletion || !plan) return undefined
  const offers = ({ kind }: ObjectName) => ofWorkload(deletion) || kind === "PersistentVolumeClaim"
  const offered: Offered[] = plan.warnings.flatMap((w): Offered[] => {
    if (w.type === "deletesOwned" && w.target.name === deletion.name)
      return w.objects.filter(offers).map((object) => ({ object, selected: true }))
    if (w.type !== "stays" || !choosable.includes(w.reason) || !offers(w.object)) return []
    const offer = { object: w.object, selected: false }
    return [w.reason === "repositoryOnly" ? { ...offer, repositoryOnly: true } : offer]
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
  return offered.map((offer) => ({
    ...offer,
    selected: chosen.some((c) => c.kind === offer.object.kind && c.name === offer.object.name),
  }))
}

/** The changes with the deletion taking exactly `chosen`. */
export function withChosen(changes: Change[], chosen: ObjectName[]): Change[] {
  const deletion = ownedDeletion(changes)
  return changes.map((c) => (c === deletion ? { ...c, with: chosen } : c))
}

/** `offered` with `object` selected or not. */
export function toggled(offered: Offered[], object: ObjectName, selected: boolean): ObjectName[] {
  return offered.flatMap((o) => {
    const same = o.object.kind === object.kind && o.object.name === object.name
    return (same ? selected : o.selected) ? [o.object] : []
  })
}

/** `warnings` without the objects in `offered`: the person chooses those in a list instead. */
export function withoutOffered(warnings: Warning[], offered: Offered[]): Warning[] {
  const listed = (object: ObjectName) =>
    offered.some((o) => o.object.kind === object.kind && o.object.name === object.name)
  return warnings.flatMap((w): Warning[] => {
    if (w.type === "stays" && (w.reason === "notSelected" || w.reason === "repositoryOnly"))
      return listed(w.object) ? [] : [w]
    if (w.type !== "deletesOwned") return [w]
    const objects = w.objects.filter((o) => !listed(o))
    return objects.length > 0 ? [{ ...w, objects }] : []
  })
}
