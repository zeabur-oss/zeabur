// What takes a plan back: the server says which changes do (`Decision.undo`), and they are planned
// and applied again like any change (https://www.nngroup.com/articles/user-control-and-freedom/).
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

/** The changes of `undo`, where the deletion of an object that the apply created names that very
 * object, so one made since under its name stays; `undefined` when an object cannot be named. */
export function undoing(
  undo: readonly Change[],
  applied: readonly Applied[],
): Change[] | undefined {
  const changes: Change[] = []
  for (const change of undo) {
    if (change.op !== "delete") {
      changes.push(change)
      continue
    }
    const { resource, name } = change
    const uid = applied.find(
      ({ target }) => target.plural === resource.resource && target.name === name,
    )?.uid
    if (!uid) return undefined
    changes.push({ ...change, uid })
  }
  return changes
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
