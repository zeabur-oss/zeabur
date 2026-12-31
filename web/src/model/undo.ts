// What undoes an applied plan. Undo is offered only where the inverse is a plain change of its
// own: scaling back to the number of pods there were, and deleting an object just created, at
// the resourceVersion its creation returned (so an object someone changed since is kept). It is
// planned and applied again like any change
// (https://www.nngroup.com/articles/user-control-and-freedom/).
import type { Schemas } from "@/api/client"

type Change = Schemas.Change
type WorkloadRef = Schemas.WorkloadRef
type Applied = Schemas.Applied

/** A workload's pods as the project document last reported them. */
export interface Pods {
  desired: number
  ready: number
}

/** Looks up a workload's pods; `undefined` when the page does not know them. */
export type PodsOf = (workload: WorkloadRef) => Pods | undefined

type Previewed = { preview?: Pick<Schemas.Preview, "rollouts"> }

/** The replicas `plan` scales `workload` from; `undefined` when it does not say. */
export const replicasBefore = ({ preview }: Previewed, workload: WorkloadRef) =>
  preview?.rollouts.find(
    (r) => r.workload.kind === workload.kind && r.workload.name === workload.name,
  )?.fromReplicas ?? undefined

/** The changes that undo `changes`, or `undefined` when they cannot be taken back as a change of
 * their own: a plan of scale changes, to the replicas `plan` scales from, or of creations, by
 * deleting what `applied` says was created at the version it was created at. */
export function undoOf(
  changes: readonly Change[],
  plan: Previewed,
  applied: readonly Applied[] = [],
): Change[] | undefined {
  if (changes.length === 0) return undefined
  // Objects written as YAML: every object the apply wrote, the last created deleted first.
  if (changes.every((c) => c.op === "create" && c.yaml)) {
    const deletes = applied.map((a) =>
      deletionOf({ ...a.target, resourceVersion: a.resourceVersion }),
    )
    return deletes.length > 0 && deletes.every((d): d is Change => d !== undefined)
      ? deletes.toReversed()
      : undefined
  }
  const undo: Change[] = []
  for (const change of changes) {
    const one = undoOne(change, plan, applied)
    if (!one) return undefined
    undo.push(one)
  }
  return undo
}

/** The change that undoes one creation or scale. */
function undoOne(change: Change, plan: Previewed, applied: readonly Applied[]): Change | undefined {
  if (change.op === "create") {
    const object = change.object
    const created = applied.find(
      (a) => a.target.kind === object?.kind && a.target.name === object.metadata.name,
    )
    return created
      ? deletionOf({ ...created.target, resourceVersion: created.resourceVersion })
      : undefined
  }
  if (change.op !== "scale") return undefined
  const before = replicasBefore(plan, change.workload)
  if (before === undefined || before === change.replicas) return undefined
  return { op: "scale", workload: change.workload, replicas: before }
}

/** The deletion of an object just created, at the version it was created at; `undefined` when
 * that version is not known. */
function deletionOf(created: {
  apiVersion: string
  plural: string
  name: string
  resourceVersion?: string | null
}): Change | undefined {
  if (!created.resourceVersion) return undefined
  return { ...deletion(created), resourceVersion: created.resourceVersion }
}

function deletion({ apiVersion, plural, name }: Omit<Schemas.PlanTarget, "kind">) {
  const [group = "", version = apiVersion] = apiVersion.includes("/")
    ? apiVersion.split("/")
    : ["", apiVersion]
  return { op: "delete" as const, resource: { group, version, resource: plural }, name }
}

/** The deletion of each object of `left`, when that is all that is left of a plan. What owned the
 * objects is gone, so the changes the plan was made from no longer find them. */
export function deletionsOf(left: readonly Schemas.PlannedObject[]): Change[] | undefined {
  if (!left.every(({ write }) => write.type === "delete")) return undefined
  return left.map(({ target, uid }) => ({ ...deletion(target), uid }))
}

/** Deletes what an apply created. The REST resource is the reviewed target's, and the version the one
 * the create returned. */
export function cleanupOf(
  applied: readonly Schemas.AppliedObject[],
  targets: readonly Schemas.PlanTarget[],
): Change[] {
  return applied
    .filter(({ verb }) => verb === "create")
    .flatMap((a) => {
      const target = targets.find(
        (t) => t.apiVersion === a.apiVersion && t.kind === a.kind && t.name === a.name,
      )
      const change = target && deletionOf({ ...target, resourceVersion: a.resourceVersion })
      return change ? [change] : []
    })
    .toReversed()
}
