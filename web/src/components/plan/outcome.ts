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
  /** The changes that take it back, from what the apply wrote, and their description for the
   * toast; planned and applied only when the person asks. */
  undo?: (applied: Schemas.Applied[]) => { changes: Schemas.Change[]; title: string } | undefined
  navigate?: (href: string) => void
}

/** Report the outcome here, or in a toast after the person leaves. `before` is how the apply of the
 * same plan ended that this goes on from. */
export async function carryOut(confirmed: Confirmed, before?: Unfinished): Promise<void> {
  const { project, plan, ask, t, locale, view, navigate } = confirmed
  const inline = confirmed.hooks?.inline
  const id = inline?.here()
    ? undefined
    : toast.loading(t("plan.applying"), { description: ask.title })
  const ending = await applyPlan(project, ask.changes, plan, ask.via, before)
  if (ending.end !== "done") {
    confirmed.hooks?.onFailed?.(ending.problem)
    if (ending.end === "refused" && inline?.here()) return inline.refused(ending.problem)
    return sayUnfinished(id, ending, confirmed)
  }
  const undo = confirmed.undo?.(ending.applied)
  markCreated(ask.changes)
  readAgain(project, ask.changes)
  confirmed.onApplied?.(plan)
  if (ask.quiet) {
    if (id !== undefined) toast.dismiss(id)
    return
  }
  const takeBackNow = undo && (() => void takeBack(project, undo, t, locale))
  const notify = () =>
    toast.success(t("toast.applied"), {
      id,
      description: ask.title,
      duration: undo || view ? WITH_ACTION_MS : undefined,
      action: takeBackNow
        ? {
            label: t("toast.undo"),
            onClick: takeBackNow,
          }
        : view && navigate
          ? { label: t("toast.view"), onClick: () => navigate(view) }
          : undefined,
    })
  if (inline?.here()) inline.applied(plan, takeBackNow, notify)
  else notify()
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

async function takeBack(
  project: string,
  ask: { changes: Schemas.Change[]; title: string },
  t: Translate,
  locale: Locale,
) {
  const id = toast.loading(t("plan.applying"), { description: ask.title })
  let plan: Schemas.PlanResponse
  try {
    plan = await zeabur.planProject(project, { changes: ask.changes })
  } catch (error) {
    fail(id, t, locale, toProblem(error))
    return
  }
  const ending = await applyPlan(project, ask.changes, plan)
  if (ending.end !== "done")
    return sayUnfinished(id, ending, {
      project,
      plan,
      ask,
      t,
      locale,
      reopen: (again, reviewed) => fallback.open(project, again, reviewed),
    })
  readAgain(project, ask.changes)
  toast.success(t("toast.undone"), { id, description: ask.title })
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
