// Carrying out a confirmed plan, after its dialog has closed: one toast follows it from "Applying…"
// to the outcome. Success names what changed and offers View (where to see it) or Undo (where the
// change can be taken back, model/undo.ts). When the project moved on since the review and nothing
// was written, the change is planned again and shown with what is new (replan.ts). An apply that
// stopped part way shows what it wrote in a dialog (stopped.tsx). Other failures
// give the reason in plain words; when Helm would undo it, the kubectl terminal with `helm list`
// typed in.
import { toast } from "sonner"

import { applyPlan } from "@/api/apply"
import { toProblem, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { projectChanged, refreshProjects } from "@/api/queries"
import { failureOf } from "@/components/plan/describe"
import { markCreated } from "@/lib/created"
import { fallback } from "@/components/plan/shell"
import type { PlanAsk, PlanHooks } from "@/components/plan/planner"
import { replansOn, type Reviewed } from "@/components/plan/replan"
import type { Locale, Translate } from "@/i18n"
import { effectsOf } from "@/model/effects"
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
  /** Where to see the change, a path and query. */
  view?: string
  /** The changes that take it back, from what the apply wrote, and their description for the
   * toast; planned and applied only when the person asks. */
  undo?: (applied: Schemas.Applied[]) => { changes: Schemas.Change[]; title: string } | undefined
  navigate: (href: string) => void
  /** Opens the plan dialog for the same change again; with `reviewed`, after the apply was
   * refused because the project moved on. */
  reopen: (ask: PlanAsk, reviewed?: Reviewed) => void
  /** The plan the person confirmed. */
  reviewed?: Reviewed
  onApplied?: () => void
  hooks?: PlanHooks
}

/** Applies a confirmed plan and reports the outcome in a toast. */
export async function carryOut(confirmed: Confirmed): Promise<void> {
  const { project, plan, ask, t, locale, view, navigate } = confirmed
  const id = toast.loading(t("plan.applying"), { description: ask.title })
  try {
    const { applied } = await applyPlan(project, ask.changes, plan, ask)
    const undo = confirmed.undo?.(applied)
    markCreated(ask.changes)
    void projectChanged(project)
    // Adopting, letting go and the details change how the project list names it.
    if (ask.changes.some((c) => namespaceOps.has(c.op))) void refreshProjects()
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
            onClick: () => void takeBack(project, undo.changes, t, locale, undo.title),
          }
        : view
          ? { label: t("toast.view"), onClick: () => navigate(view) }
          : undefined,
    })
  } catch (error) {
    const problem = toProblem(error)
    confirmed.hooks?.onFailed?.(problem)
    if (effectsOf(problem)) {
      toast.dismiss(id)
      void projectChanged(project)
      fallback.stopped({ project, ask, plan, problem, onApplied: confirmed.onApplied })
      return
    }
    if (replansOn(problem)) {
      toast.dismiss(id)
      void projectChanged(project)
      confirmed.reopen(ask, confirmed.reviewed ?? { objects: [] })
      return
    }
    fail(id, t, locale, error, () => confirmed.reopen(ask))
  }
}

async function takeBack(
  project: string,
  undo: Schemas.Change[],
  t: Translate,
  locale: Locale,
  title: string,
) {
  const id = toast.loading(t("plan.applying"), { description: title })
  let plan: Schemas.PlanResponse | undefined
  try {
    plan = await zeabur.planProject(project, { changes: undo })
    await applyPlan(project, undo, plan)
    void projectChanged(project)
    toast.success(t("toast.undone"), { id, description: title })
  } catch (error) {
    const problem = toProblem(error)
    if (!plan || !effectsOf(problem)) return fail(id, t, locale, error)
    toast.dismiss(id)
    void projectChanged(project)
    fallback.stopped({ project, ask: { title, changes: undo }, plan, problem })
  }
}

/** Reports a failed apply. `review` plans the change afresh. */
function fail(
  id: string | number,
  t: Translate,
  locale: Locale,
  error: unknown,
  review?: () => void,
) {
  const problem = toProblem(error)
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
