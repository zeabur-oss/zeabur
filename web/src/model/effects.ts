// What an apply that stopped had done, from the members the server sends with its problem, never
// from the wording of `detail`.
import type { Problem, Schemas } from "@/api/client"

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

/** The write whose answer was lost, and the change that asks for it in the new plan. */
export interface Uncertain {
  object: Written
  change?: number
}

const same = (a: Written, { target }: Schemas.PlannedObject) =>
  a.apiVersion === target.apiVersion && a.kind === target.kind && a.name === target.name

/** What an apply of `plan` that stopped leaves to do. */
export interface Rest {
  /** The changes without the creations the cluster confirmed, which a new plan would refuse. */
  changes: Schemas.Change[]
  uncertain?: Uncertain
  /** The objects after the write it stopped at, which were not sent. */
  notSent: Schemas.PlanTarget[]
}

export function restOf(changes: readonly Schemas.Change[], plan: Planned, problem: Problem): Rest {
  const { done, uncertain } = effectsOf(problem) ?? { done: [] }
  const isDone = (object: Schemas.PlannedObject) => done.some((written) => same(written, object))
  const kept = [...changes.keys()].filter((index) => {
    const created = plan.objects.filter((object) => object.change === index)
    return created.length === 0 || !created.every(isDone)
  })
  const planned = uncertain && plan.objects.find((object) => same(uncertain, object))
  const at = kept.length === 1 ? 0 : kept.indexOf(planned?.change ?? -1)
  return {
    changes: kept.flatMap((index) => changes[index] ?? []),
    uncertain: uncertain && { object: uncertain, change: at < 0 ? undefined : at },
    notSent: problem.failed
      ? plan.objects.slice(problem.failed.step + 1).map(({ target }) => target)
      : [],
  }
}
