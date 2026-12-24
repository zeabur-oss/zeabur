// What an apply that stopped had done, from the members the server sends with its problem, never
// from the wording of `detail`.
import type { Problem, Schemas } from "@/api/client"
import { deletionAt } from "@/model/undo"

type Written = Schemas.AppliedObject

export interface Effects {
  /** The writes kube-apiserver confirmed, in order. */
  done: Written[]
  /** The write it refused. */
  refused?: Written
  /** The write whose answer was lost: it may or may not have been made. */
  uncertain?: Written
}

/** `undefined` when nothing was written, and from a server that does not say. */
export function effectsOf(problem: Problem): Effects | undefined {
  const done = problem.applied ?? []
  const uncertain = problem.unknown ?? undefined
  if (done.length === 0 && !uncertain) return undefined
  return { done, uncertain, refused: uncertain ? undefined : problem.failed?.object }
}

/** The verbs the page has words for; a server that sends none, or a new one, wrote it. */
export type Verb = "create" | "patch" | "delete" | "write"

export const verbOf = ({ verb }: Written): Verb =>
  verb === "create" || verb === "patch" || verb === "delete" ? verb : "write"

/**
 * What a new plan of the same changes says about a write whose answer was lost:
 * - `made`: the object already is as the change asks.
 * - `notMade`: the object is as it was at the review.
 * - `replaced`: another object has the name now.
 * - `exists`: an object to create is there, and nothing says who created it.
 * - `unsure`: the object differs, and nothing says who changed it.
 */
export type Verdict = "made" | "notMade" | "replaced" | "exists" | "unsure"

type Planned = Pick<Schemas.PlanResponse, "objects">

/** A Secret's values are hidden and a deletion shows only in the metadata, so those two need the
 * version. A status changes the version of any other object, so its text decides. */
const unchanged = (before: Schemas.PlannedObject, after: Schemas.PlannedObject) =>
  before.target.kind === "Secret" || before.write.type === "delete"
    ? before.resourceVersion === after.resourceVersion
    : before.beforeYaml === after.beforeYaml

export function verdictOf(uncertain: Written, reviewed: Planned, now: Planned): Verdict {
  const before = reviewed.objects.find((object) => same(uncertain, object))
  const after = now.objects.find((object) => same(uncertain, object))
  if (!after) return "made"
  if (before?.uid && after.uid && before.uid !== after.uid) return "replaced"
  if (before && unchanged(before, after)) return "notMade"
  return after.write.type !== "delete" && after.changes.length === 0 ? "made" : "unsure"
}

/** The same from a refusal of the new plan; `undefined` when it says nothing about the write. */
export function verdictOfRefusal(
  { object, change }: Uncertain,
  refusal: Problem,
): Verdict | undefined {
  if ((refusal.at?.change ?? change) !== change) return undefined
  if (object.verb === "delete" && refusal.kind === "not-found") return "made"
  if (object.verb === "create" && refusal.kind === "already-exists") return "exists"
  return undefined
}

/** The changes without the one that `refusal` says is about an object already gone, or already
 * there; `undefined` for another refusal, or when no other change is left. */
export function withoutRefused(changes: readonly Schemas.Change[], refusal: Problem) {
  const index = refusal.at?.change
  if (index === undefined || !["not-found", "already-exists"].includes(refusal.kind))
    return undefined
  const others = changes.filter((_, i) => i !== index)
  return others.length > 0 ? others : undefined
}

/** The write whose answer was lost, and the change that asks for it in the new plan. */
export interface Uncertain {
  object: Written
  change?: number
}

const same = (a: Written, { target }: Schemas.PlannedObject) =>
  a.apiVersion === target.apiVersion && a.kind === target.kind && a.name === target.name

/** What an apply of `plan` that stopped leaves to do. */
export interface Rest {
  /** Empty when nothing is left, or when it cannot be asked for again without what is done. */
  changes: Schemas.Change[]
  uncertain?: Uncertain
  /** The objects after the write it stopped at, which were not sent. */
  notSent: Schemas.PlanTarget[]
}

/** A change, and the objects of the plan it stands for where the plan says. */
interface Part {
  change: Schemas.Change
  objects: Schemas.PlannedObject[]
}

/**
 * A plan of a creation refuses an object that is there, and one of a deletion an object that is
 * gone. So a creation or deletion that is partly done is asked for again object by object, as it
 * was reviewed. Any other change is planned again whole, and leaves what already is as asked.
 */
export function restOf(changes: readonly Schemas.Change[], plan: Planned, problem: Problem): Rest {
  const { done, uncertain } = effectsOf(problem) ?? { done: [] }
  const isDone = (object: Schemas.PlannedObject) => done.some((written) => same(written, object))
  const isUncertain = (object: Schemas.PlannedObject) =>
    uncertain !== undefined && same(uncertain, object)
  const partsOf = (change: Schemas.Change, index: number): Part[] | undefined => {
    const objects = plan.objects.filter((object) => object.change === index)
    const left = objects.filter((object) => !isDone(object))
    if (objects.length > 0 && left.length === 0) return []
    const whole = [{ change, objects }]
    if (change.op === "create" || !creations.has(change.op)) return whole
    const untouched = !objects.some((object) => isDone(object) || isUncertain(object))
    if (untouched) return whole
    return eachCreated(left) ?? (left.length === objects.length ? whole : undefined)
  }
  // The plan does not say which change deletes an object, so only a request of nothing but
  // deletions is taken apart.
  const parts = changes.every(({ op }) => op === "delete")
    ? [eachDeleted(plan.objects.filter((object) => !isDone(object)))]
    : changes.map(partsOf)
  const known = parts.every((part) => part !== undefined) ? parts.flat() : []
  const at = known.findIndex(({ objects }) => objects.some(isUncertain))
  return {
    changes: known.map(({ change }) => change),
    uncertain: uncertain && {
      object: uncertain,
      change: at >= 0 ? at : known.length === 1 ? 0 : undefined,
    },
    notSent: problem.failed
      ? plan.objects.slice(problem.failed.step + 1).map(({ target }) => target)
      : [],
  }
}

/** A creation of each object; `undefined` when the apply was to fill one in, such as a generated
 * password, which the plan shows only as a stand-in. */
function eachCreated(objects: Schemas.PlannedObject[]): Part[] | undefined {
  const parts = objects.flatMap((object) =>
    object.write.type === "create" && !object.fills?.length
      ? [{ change: { op: "create" as const, object: object.write.body }, objects: [object] }]
      : [],
  )
  return parts.length === objects.length ? parts : undefined
}

/** A deletion of each object; `undefined` when the plan also changes one that stays. */
function eachDeleted(objects: Schemas.PlannedObject[]): Part[] | undefined {
  if (!objects.every(({ write }) => write.type === "delete")) return undefined
  return objects.map((object) => ({ change: deletionAt(object.target), objects: [object] }))
}

const creations = new Set<Schemas.Change["op"]>([
  "create",
  "createBuiltService",
  "createImageService",
])

/** Whether `changes` only create objects, so deleting what they created takes them back. */
export const onlyCreates = (changes: readonly Schemas.Change[]) =>
  changes.every(({ op }) => creations.has(op))
