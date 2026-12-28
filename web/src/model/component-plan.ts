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

export const failuresOf = (plan: Plan) => ({
  steps: plan.steps.filter((s) => s.state === "failed" && !repeatsUpgrade(plan, s)),
  checks: plan.checks.filter((c) => c.state === "failed"),
})

const hasFailed = (plan: Plan) =>
  [...plan.steps, ...plan.checks].some(({ state }) => state === "failed")

/** What the drawer's main button does; every one but `takeOver` writes the plan as it is. */
export type Next =
  | "install"
  | "reinstall"
  | "takeOver"
  | "update"
  | "continue"
  | "applyChanges"
  | "save"

/** The one next step, or none when the component is as the person wants it. `stopped`: this tab
 * began to install it and an error ended that. */
export function nextOf(
  plan: Plan,
  installed: ComponentEntry["installed"],
  { changed, stopped }: { changed: boolean; stopped: boolean },
): Next | undefined {
  if (plan.done) return changed ? "save" : undefined
  if (conflictsOf(plan).length > 0) return "takeOver"
  if (stopped || hasFailed(plan)) return "reinstall"
  const installation = installed?.installation
  if (!installation) return "install"
  if (updateOf(installation)) return "update"
  const begun = plan.steps.some((s) => s.state !== "pending")
  return installation.unstarted?.length || begun ? "continue" : "applyChanges"
}

/** Whether `plan` restarts a database, or writes another component that runs already. */
export const touchesOthers = (plan: Plan, id: string, running: ReadonlySet<string>) =>
  plan.warnings.some((w) => w.type === "restarts") ||
  plan.steps.some((s) => s.component !== id && s.state === "pending" && running.has(s.component))
