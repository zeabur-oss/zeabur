// An apply that stops part way or gets no answer opens the recovery dialog.
// If the project changed before the first write, show a new plan.
import { toast } from "sonner"

import { applyPlan } from "@/model/apply"
import { toProblem, type Problem, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { projectChanged } from "@/api/queries/projects"
import { refreshProjects } from "@/api/query-client"
import { failureOf } from "@/components/plan/failure"
import { markCreated } from "@/lib/created"
import { fallback, type OnApplied } from "@/components/plan/shell"
import type { PlanAsk, PlanHooks } from "@/components/plan/planner"
import { asksMore } from "@/model/decision"
import { undoing } from "@/model/undo"
import type { Reviewed } from "@/components/plan/replan"
import type { Locale, Translate } from "@/i18n"
import type { Unfinished } from "@/model/effects"
import { namespaceOps } from "@/model/project"

/** Toasts with an action stay long enough to reach it. */
const WITH_ACTION_MS = 10_000

export interface Confirmed {
  project: string
  /** The plan the person confirmed. */
  plan: Schemas.PlanResponse
  ask: PlanAsk
  t: Translate
  locale: Locale
  /** Opens the plan dialog for the same change again; with `reviewed`, after the apply was
   * refused because the project moved on. */
  reopen: (ask: PlanAsk, reviewed?: Reviewed) => void
  onApplied?: OnApplied
  hooks?: PlanHooks
  /** Where to see the change, a path and query. */
  view?: string
  navigate?: (href: string) => void
  /** The toast that said the change was being planned. */
  toast?: string | number
  /** What to say when it is done, for an undo, which has none of its own; "Applied" when left out. */
  done?: string
  /** What was done; the ask's title when left out. */
  description?: string
}

/** Report the outcome here, or in a toast after the person leaves. `before` is how the apply of the
 * same plan ended that this goes on from. */
export async function carryOut(confirmed: Confirmed, before?: Unfinished): Promise<void> {
  const { project, plan, ask, t } = confirmed
  const inline = confirmed.hooks?.inline
  const id = inline?.here()
    ? undefined
    : toast.loading(t("plan.applying"), { id: confirmed.toast, description: ask.title })
  const ending = await applyPlan(project, ask.changes, plan, ask.via, before)
  if (ending.end !== "done") {
    confirmed.hooks?.onFailed?.(ending.problem)
    if (ending.end === "refused" && inline?.here()) return inline.refused(ending.problem)
    return sayUnfinished(id, ending, confirmed)
  }
  const undo =
    !confirmed.done && plan.decision.undo ? undoing(plan.decision.undo, ending.applied) : undefined
  markCreated(ask.changes)
  readAgain(project, ask.changes)
  confirmed.onApplied?.(plan)
  if (ask.quiet) {
    if (id !== undefined) toast.dismiss(id)
    return
  }
  const takeBackNow =
    undo &&
    (() => {
      const { title, service } = ask
      const back = { title: t("toast.undoOf", title), service, changes: undo }
      void follow(confirmed, back, { description: title, done: t("toast.undone") })
    })
  const notify = () => sayApplied(id, confirmed, takeBackNow)
  if (inline?.here()) inline.applied(plan, takeBackNow, notify)
  else notify()
}

/** Why a domain has no HTTPS. */
export function httpOnlySentence(
  t: Translate,
  warning: Extract<Schemas.PlanWarning, { type: "httpOnly" }>,
): string {
  switch (warning.reason) {
    case "certificatesElsewhere":
      return t("warn.httpOnlyElsewhere", warning.hostname, warning.route ?? "")
    case "wildcardNeedsDns01":
      return t("warn.httpOnlyWildcard", warning.hostname)
    default:
      return t("warn.httpOnlyNoIssuer", warning.hostname)
  }
}

const viewOf = ({ t, view, navigate }: Confirmed) =>
  view && navigate ? { label: t("toast.view"), onClick: () => navigate(view) } : undefined

const stillMissing = (
  t: Translate,
  { warnings }: Schemas.PlanResponse,
  waiting: Schemas.WorkloadRef[],
) => {
  const names = waiting.map((w) => w.name)
  return t("common.sentences", [
    names.length > 0 ? t("warn.restartNeeded", t("common.list", names)) : undefined,
    ...warnings.map((w) => (w.type === "httpOnly" ? httpOnlySentence(t, w) : undefined)),
  ])
}

/** Says that it is done, with what is still missing and the one thing to do next: a restart that
 * has to come, undo it, or see it. */
function sayApplied(id: string | number | undefined, confirmed: Confirmed, undo?: () => void) {
  const { plan, ask, t } = confirmed
  const waiting = waitingFor(plan, ask)
  const restart = waiting.length > 0 && {
    label: t("action.restart"),
    onClick: () => void follow(confirmed, restartOf(t, waiting)),
  }
  const action = undo ? { label: t("toast.undo"), onClick: undo } : viewOf(confirmed)
  toast.success(confirmed.done ?? t("toast.applied"), {
    id,
    description: stillMissing(t, plan, waiting) || (confirmed.description ?? ask.title),
    duration: restart || action ? WITH_ACTION_MS : undefined,
    cancel: restart || undefined,
    action,
  })
}

function readAgain(project: string, changes: Schemas.Change[]) {
  void projectChanged(project)
  // Adopting, letting go and the details change how the project list names it.
  if (changes.some((c) => namespaceOps.has(c.op))) void refreshProjects()
}

/** Says how an apply ended that did not write everything. */
function sayUnfinished(id: string | number | undefined, ending: Unfinished, confirmed: Confirmed) {
  const { project, plan, ask, t, locale, reopen } = confirmed
  if (ending.end === "refused") return fail(id, t, locale, ending.problem, () => reopen(ask))
  if (id !== undefined) toast.dismiss(id)
  readAgain(project, ask.changes)
  if (ending.end === "changed") reopen(ask, plan)
  else fallback.stopped({ confirmed, ending })
}

/** The services that read what changed and keep the old values until they restart. */
const waitingFor = ({ warnings }: Schemas.PlanResponse, { changes }: PlanAsk) =>
  changes.some((c) => c.op === "restart")
    ? []
    : warnings.flatMap((w) => (w.type === "restartNeeded" ? w.workloads : []))

const restartOf = (t: Translate, workloads: Schemas.WorkloadRef[]): PlanAsk => ({
  title: t(
    "title.restart",
    t(
      "common.list",
      workloads.map((w) => w.name),
    ),
  ),
  changes: workloads.map((workload) => ({ op: "restart", workload })),
})

/** Plans what a toast offers next, and applies it unless the server asks, such as for an undo that
 * interrupts. */
async function follow(
  { project, t, locale }: Confirmed,
  ask: PlanAsk,
  said: Pick<Confirmed, "description" | "done"> = {},
) {
  const id = toast.loading(t("plan.planning"), { description: ask.title })
  try {
    const plan = await zeabur.planProject(project, { changes: ask.changes })
    if (asksMore(plan.decision)) {
      toast.dismiss(id)
      return fallback.open(project, ask, undefined, { initial: plan })
    }
    await carryOut({
      project,
      plan,
      ask,
      t,
      locale,
      toast: id,
      ...said,
      reopen: (again, reviewed) => fallback.open(project, again, reviewed),
    })
  } catch (error) {
    fail(id, t, locale, toProblem(error))
  }
}

/** Reports a failed apply. `review` plans the change afresh. */
function fail(
  id: string | number | undefined,
  t: Translate,
  locale: Locale,
  problem: Problem,
  review?: () => void,
) {
  const failure = failureOf(t, locale, problem)
  const action =
    failure.review && review ? { label: t("plan.replan"), onClick: () => review() } : undefined
  toast.error(failure.title, {
    id,
    description: failure.description,
    duration: WITH_ACTION_MS,
    action,
  })
}
