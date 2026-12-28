// What a component's install plan asks of a person, and the one thing to do next with it.
import type { Schemas } from "@/api/client"
import type { ComponentEntry } from "@/model/component-list"
import { updateOf } from "@/model/component-state"

type Plan = Schemas.ComponentPlan

export type Values = Schemas.ComponentRequestValues

/** What a plan asks for. */
export type Fields = Pick<Plan, "forms" | "releases" | "secrets">

export const isMissing = (fields: Fields) =>
  fields.secrets.some((s) => s.state === "missing") ||
  fields.releases.some((r) => r.problems.length > 0)

export const givenLayer = (values: Values, release: Schemas.ComponentRelease) =>
  values[release.component]?.releases?.[release.release]

export const givenSecret = (values: Values, secret: Schemas.ComponentSecret) =>
  values[secret.component]?.secrets?.[secret.key]

/** Whether `values` differ from the ones that the cluster holds. */
export const isChanged = (fields: Fields, values: Values) =>
  fields.secrets.some((s) => givenSecret(values, s)) ||
  fields.releases.some((r) => {
    const given = givenLayer(values, r)
    return given !== undefined && JSON.stringify(given) !== JSON.stringify(r.layer)
  })

/** The writes that wait for a decision: another tool set their fields to other values. */
export const conflictsOf = (plan: Plan) =>
  plan.steps
    .flatMap((step) => step.writes)
    .filter((write) => (write.conflicts?.length ?? 0) > 0 && !write.takeOver)

/** The take-over of every field that `writes` conflict on. */
export const takeOverOf = (writes: Schemas.ObjectWrite[]): Schemas.TakeOver[] =>
  writes.map(({ kind, name, namespace, conflicts }) => ({
    kind,
    name,
    namespace,
    fields: (conflicts ?? []).map((c) => c.field),
  }))

/** Whether `plan` holds something to decide that the person has not seen in `seen`. */
export const needsDecision = (plan: Plan, seen: Plan | undefined) => {
  const known = new Set(seen?.warnings.map((w) => JSON.stringify(w)))
  return (
    (seen !== undefined &&
      (seen.catalogVersion !== plan.catalogVersion ||
        (seen.next != null && seen.next !== plan.next))) ||
    isMissing(plan) ||
    conflictsOf(plan).length > 0 ||
    plan.warnings.some((w) => !known.has(JSON.stringify(w)))
  )
}

export const isUpgrade = ({ summary }: Pick<Schemas.ReleaseProblem, "summary">) =>
  summary?.key === "problem.summary.veleroLocation" ||
  summary?.key === "problem.summary.builderAgent"

/** Why an update can't run yet, each reason once: of the plan, and of what `apply` refused. */
export function upgradesOf(
  plan: Plan | undefined,
  refused: Pick<Schemas.ReleaseProblem, "summary"> | null | undefined,
) {
  const problems = plan?.releases.flatMap((r) => r.problems) ?? []
  const summaries = [...problems, ...(refused ? [refused] : [])]
    .filter(isUpgrade)
    .flatMap((p) => p.summary ?? [])
  return [...new Map(summaries.map((s) => [s.key, s])).values()]
}

/** Whether the steps before the update are all that is left to do: no setting is missing. */
export const waitsForUpgrade = (plan: Plan) =>
  plan.progress.verdict === "needsInput" &&
  isMissing(plan) &&
  plan.secrets.every((s) => s.state !== "missing") &&
  plan.releases.every((r) => r.problems.every(isUpgrade))

/** What to know before the plan runs. Rights and tests are a decision only on first install. */
export const warningsOf = (plan: Plan | undefined, installed: boolean) =>
  !plan || plan.done
    ? []
    : plan.warnings.filter((w) => !installed || (w.type !== "privileged" && w.type !== "untested"))

/** A failed step can repeat the release's upgrade instructions, including the raw URL. */
export function repeatsUpgrade(plan: Plan, step: Schemas.ComponentStep) {
  return plan.releases.some(
    (r) =>
      r.component === step.component &&
      r.release === step.release &&
      r.problems.some((p) => isUpgrade(p) && p.detail && step.message?.includes(p.detail)),
  )
}

export type Next =
  | "install"
  | "review"
  | "takeOver"
  | "update"
  | "continue"
  | "applyChanges"
  | "save"

/** Whether the component itself was written. A component it needs doesn't count. */
export const isBegun = ({ progress, releases, steps }: Plan) =>
  steps.some((s) => s.component === progress.component && s.state !== "pending") ||
  releases.some((r) => r.component === progress.component && r.settingsVersion)

/** Changes to a draft can always be checked. Only a fresh plan can be confirmed. */
export function nextOf(
  plan: Plan,
  installed: ComponentEntry["installed"],
  { changed }: { changed: boolean },
): Next | undefined {
  if (conflictsOf(plan).length > 0 && plan.progress.verdict === "needsReview") return "takeOver"
  if (!plan.next) return changed ? (plan.done ? "save" : "review") : undefined
  const installation = installed?.installation
  if (!installation) return isBegun(plan) ? "continue" : "install"
  if (updateOf(installation)) return "update"
  return installation.unstarted?.length ? "continue" : "applyChanges"
}

/** Whether `plan` restarts a database, or writes another component that runs already. */
export const touchesOthers = (plan: Plan, id: string, running: ReadonlySet<string>) =>
  plan.warnings.some((w) => w.type === "restarts") ||
  plan.steps.some((s) => s.component !== id && s.state === "pending" && running.has(s.component))
