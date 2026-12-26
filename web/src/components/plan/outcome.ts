// Carrying out a confirmed plan, after its dialog has closed: one toast follows it from "Applying…"
// to the outcome. Success names what changed and offers View (where to see it) or Undo (where the
// change can be taken back, model/undo.ts). When the project moved on since the review and nothing
// was written, the change is planned again and shown with what is new (replan.ts). An apply that
// stopped part way shows what it wrote in a dialog, and one that got no answer says so there
// (stopped.tsx). Other failures
// give the reason in plain words; when Helm would undo it, the kubectl terminal with `helm list`
// typed in.
import { toast } from "sonner"

import { applyPlan } from "@/model/apply"
import { toProblem, type Problem, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { projectChanged, refreshProjects } from "@/api/queries"
import { failureOf } from "@/components/plan/describe"
import { markCreated } from "@/lib/created"
import { fallback } from "@/components/plan/shell"
import type { PlanAsk, PlanHooks } from "@/components/plan/planner"
import type { Reviewed } from "@/components/plan/replan"
import type { Locale, Translate } from "@/i18n"
import type { Unfinished } from "@/model/effects"
import { namespaceOps } from "@/model/project"

/** Toasts with an action stay long enough to reach it. */
const WITH_ACTION_MS = 10_000

interface Applying {
  project: string
  /** The plan the person confirmed. */
  plan: Schemas.PlanResponse
  ask: PlanAsk
  t: Translate
  locale: Locale
  /** Opens the plan dialog for the same change again; with `reviewed`, after the apply was
   * refused because the project moved on. */
  reopen: (ask: PlanAsk, reviewed?: Reviewed) => void
  onApplied?: () => void
  hooks?: PlanHooks
}

export interface Confirmed extends Applying {
  /** Where to see the change, a path and query. */
  view?: string
  /** The changes that take it back, from what the apply wrote, and their description for the
   * toast; planned and applied only when the person asks. */
  undo?: (applied: Schemas.Applied[]) => { changes: Schemas.Change[]; title: string } | undefined
  navigate: (href: string) => void
}

/** Applies a confirmed plan and reports the outcome in a toast. */
export async function carryOut(confirmed: Confirmed): Promise<void> {
  const { project, plan, ask, t, locale, view, navigate } = confirmed
  const id = toast.loading(t("plan.applying"), { description: ask.title })
  const ending = await applyPlan(project, ask.changes, plan, ask)
  if (ending.end !== "done") {
    confirmed.hooks?.onFailed?.(ending.problem)
    return sayUnfinished(id, ending, confirmed)
  }
  const undo = confirmed.undo?.(ending.applied)
  markCreated(ask.changes)
  readAgain(project, ask.changes)
  confirmed.onApplied?.()
  if (ask.quiet) {
    toast.dismiss(id)
    return
  }
  toast.success(t("toast.applied"), {
    id,
    description: ask.title,
    duration: undo || view ? WITH_ACTION_MS : undefined,
    action: undo
      ? {
          label: t("toast.undo"),
          onClick: () => void takeBack(project, undo, t, locale),
        }
      : view
        ? { label: t("toast.view"), onClick: () => navigate(view) }
        : undefined,
  })
}

function readAgain(project: string, changes: Schemas.Change[]) {
  void projectChanged(project)
  // Adopting, letting go and the details change how the project list names it.
  if (changes.some((c) => namespaceOps.has(c.op))) void refreshProjects()
}

/** Says how an apply ended that did not write everything. */
function sayUnfinished(id: string | number, ending: Unfinished, applying: Applying) {
  const { project, plan, ask, t, locale, reopen, onApplied, hooks } = applying
  if (ending.end === "refused") return fail(id, t, locale, ending.problem, () => reopen(ask))
  toast.dismiss(id)
  readAgain(project, ask.changes)
  if (ending.end === "changed") reopen(ask, plan)
  else fallback.stopped({ project, ask, plan, ending, onApplied, hooks })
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
  id: string | number,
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
