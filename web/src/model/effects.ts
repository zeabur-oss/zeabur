// What an apply that stopped had done, from the members the server sends with its problem, never
// from the wording of `detail`.
import { ApiError, toProblem, type Problem, type Schemas } from "@/api/client"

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
  /** The answer to the write after `problem.applied` was lost. */
  lost: boolean
}

/** How an apply ended whose request failed with `error`. `before` is how the apply ended that it went
 * on from: that stays true when the request got no further. */
export function unfinished(error: unknown, before?: Unfinished): Unfinished {
  const problem = toProblem(error)
  if (effectsOf(problem)) return { end: "stopped", problem, lost: !!problem.unknown }
  const applied = before?.problem.applied
  // A proxy's 5xx and a bug in Zeabur name no write either.
  if (!(error instanceof ApiError) || (problem.kind === "internal" && !problem.failed))
    return { end: "unknown", problem: { ...problem, applied }, lost: true }
  if (before && !problem.failed) {
    const { unknown } = before.problem
    return { end: "stopped", problem: { ...problem, applied, unknown }, lost: before.lost }
  }
  return { end: problem.kind === "changed" ? "changed" : "refused", problem, lost: false }
}

/** Why the writes that are left can't be sent as they were reviewed: the cluster has moved on. */
const movedOn = new Set<Problem["kind"]>([
  "changed",
  "conflict",
  "already-exists",
  "not-found",
  "managed",
])

/**
 * What the person can do after an apply that stopped:
 * - `send`: the writes that are left. A change that created some of its `objects` can't be planned
 *   again, so one more creation is only ever sent again.
 * - `skip`: an object to create is there and nothing says who created it, so it is theirs to take
 *   as it is.
 * - `review`: a new plan. */
export function nextOf(
  { problem }: Unfinished,
  objects: readonly Pick<Schemas.PlannedObject, "change">[],
): "send" | "skip" | "review" {
  const { applied = [], unknown, failed, kind } = problem
  if (unknown?.uid) return unknown.verb === "create" ? "skip" : "review"
  if (unknown) return "send"
  const change = failed && objects[failed.step]?.change
  const created = applied.some((w, at) => w.verb === "create" && objects[at]?.change === change)
  if (change !== undefined && failed?.object.verb === "create" && created) return "send"
  return failed?.dryRun || movedOn.has(kind) ? "review" : "send"
}

/** The places of the `changes` that are not done once the first `done` of the planned `objects` are.
 * A change that names no object of its own stays. */
export function changesLeft(
  changes: readonly Schemas.Change[],
  objects: readonly Pick<Schemas.PlannedObject, "change">[],
  done: number,
): number[] {
  const of = (from: number, to?: number) => new Set(objects.slice(from, to).map((o) => o.change))
  const made = of(0, done)
  const left = of(done)
  return changes.map((_, at) => at).filter((at) => !made.has(at) || left.has(at))
}

/** The verbs the page has words for; a server that sends none, or a new one, wrote it. */
export type Verb = "create" | "patch" | "delete" | "write"

export const verbOf = ({ verb }: Written): Verb =>
  verb === "create" || verb === "patch" || verb === "delete" ? verb : "write"

const creations = new Set<Schemas.Change["op"]>([
  "create",
  "createBuiltService",
  "createImageService",
])

/** Whether `changes` only create objects, so deleting what they created takes them back. */
export const onlyCreates = (changes: readonly Schemas.Change[]) =>
  changes.every((c) => creations.has(c.op) || (c.op === "compose" && !c.managed?.length))
