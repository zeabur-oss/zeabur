// What an apply that stopped had done, from the members the server sends with its problem, never
// from the wording of `detail`.
import { ApiError, toProblem, type Problem, type Schemas } from "@/api/client"

type Written = Schemas.AppliedObject
type Named = Pick<Schemas.PlanTarget, "apiVersion" | "kind" | "name">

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

/** How an apply ended:
 * - `done`: every write is made.
 * - `stopped`: some writes are made, or one may be; the problem says which.
 * - `refused`: nothing is written.
 * - `changed`: nothing is written, because the project moved on after the review.
 * - `unknown`: no answer came, so nothing says what is written. */
export type Ending = { end: "done"; applied: Schemas.Applied[] } | Unfinished

export interface Unfinished {
  end: "stopped" | "refused" | "changed" | "unknown"
  problem: Problem
}

/** How an apply ended whose request failed with `error`. */
export function unfinished(error: unknown): Unfinished {
  const problem = toProblem(error)
  if (effectsOf(problem)) return { end: "stopped", problem }
  // A proxy's 5xx and a bug in Zeabur name no write either.
  if (!(error instanceof ApiError) || (problem.kind === "internal" && !problem.failed))
    return { end: "unknown", problem }
  return { end: problem.kind === "changed" ? "changed" : "refused", problem }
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
 * - `unread`: there is nothing to compare.
 * - `unsure`: the object differs, and nothing says who changed it.
 */
export type Verdict = "made" | "notMade" | "replaced" | "exists" | "unsure" | "unread"

type Planned = Pick<Schemas.PlanResponse, "objects">

/** A Secret's values are hidden and a deletion shows only in the metadata, so those two need the
 * version. A status changes the version of any other object, so its text decides. */
const evidence = (object: Schemas.PlannedObject) =>
  object.target.kind === "Secret" || object.write.type === "delete"
    ? object.resourceVersion
    : object.beforeYaml

export function verdictOf(uncertain: Written, reviewed: Planned, now: Planned): Verdict {
  const before = reviewed.objects.find((object) => same(uncertain, object.target))
  const after = now.objects.find((object) => same(uncertain, object.target))
  if (!after) return "made"
  if (before?.uid && after.uid && before.uid !== after.uid) return "replaced"
  const was = before && evidence(before)
  const current = evidence(after)
  if (!was || !current) return "unread"
  if (was === current) return "notMade"
  return after.write.type !== "delete" && after.changes.length === 0 ? "made" : "unsure"
}

/** Whether `refusal` of the new plan says that the object to create, whose answer was lost, is there. */
export const existsNow = (uncertain: Written, { kind, failed }: Problem): boolean =>
  uncertain.verb === "create" &&
  kind === "already-exists" &&
  failed != null &&
  same(uncertain, failed.object)

const same = (a: Named, b: Named) =>
  a.apiVersion === b.apiVersion && a.kind === b.kind && a.name === b.name

/** The objects of a plan whose apply stopped, for a new plan of the same changes. The server works
 * out what is left from them. */
export type Resume = Schemas.ResumedObject[]

/** `plan` after its apply stopped with `problem`; `earlier` when that plan was itself of what was
 * left. The writes confirmed are the first ones of the plan. */
export function resumeOf(plan: Planned, problem: Problem, earlier: Resume = []): Resume {
  const { done } = effectsOf(problem) ?? { done: [] }
  const planned = plan.objects.map(({ target, uid, write }, i) => ({
    target,
    uid: done[i]?.uid ?? uid,
    deletes: write.type === "delete",
    done: i < done.length,
  }))
  const before = earlier.filter((o) => !planned.some(({ target }) => same(o.target, target)))
  return [...before, ...planned]
}

/** `resume` with `object` taken as created, whoever created it. The write after it, of what the
 * person edited in a template's object, is still to do. */
export function accepted(resume: Resume, object: Written): Resume {
  const created = resume.findIndex((o) => !o.done && same(o.target, object))
  return resume.map((o, i) => (i === created ? { ...o, uid: undefined, done: true } : o))
}

/** The objects `plan` still has to write: a change that already is as asked writes nothing, but
 * for what the person edited in a template, which an upgrade keeps only once it is Zeabur's. */
export const leftOf = ({ objects }: Planned) =>
  objects.filter(
    ({ write, changes }) =>
      write.type === "create" ||
      write.type === "delete" ||
      (write.type === "apply" && write.fieldManager !== "zeabur-catalog") ||
      changes.length > 0,
  )

const creations = new Set<Schemas.Change["op"]>([
  "create",
  "createBuiltService",
  "createImageService",
])

/** Whether `changes` only create objects, so deleting what they created takes them back. */
export const onlyCreates = (changes: readonly Schemas.Change[]) =>
  changes.every((c) => creations.has(c.op) || (c.op === "compose" && !c.managed?.length))
