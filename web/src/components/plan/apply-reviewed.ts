import { useNavigate } from "@tanstack/react-router"
import type { Schemas } from "@/api/client"
import { undoTitle } from "@/components/plan/describe"
import { carryOut, type Confirmed } from "@/components/plan/outcome"
import type { PlanAsk } from "@/components/plan/planner"
import type { After } from "@/components/plan/shell"
import { useI18n, useT, type Translate } from "@/i18n"
import { destinationOf } from "@/model/destination"
import { undoOf } from "@/model/undo"

/** The changes that undo what an apply of `ask` wrote. There are none for the rest of an apply
 * that stopped: what it wrote before would stay. */
function undoAsk(
  t: Translate,
  ask: PlanAsk,
  plan: Schemas.PlanResponse,
  applied: Schemas.Applied[],
) {
  const changes = ask.resume ? undefined : undoOf(ask.changes, plan, applied)
  return changes ? { changes, title: undoTitle(t, changes, ask.changes) } : undefined
}

/** The dialog and the draft apply the plan they read. */
export function useApplyReviewed(
  project: string,
  reopen: Confirmed["reopen"],
  { onApplied, hooks }: After,
) {
  const t = useT()
  const { locale } = useI18n()
  const navigate = useNavigate()
  return (ask: PlanAsk, plan: Schemas.PlanResponse) => {
    void carryOut({
      project,
      plan,
      ask,
      t,
      locale,
      view: ask.view ?? destinationOf(project, ask.changes, plan, ask.service),
      undo: (applied) => undoAsk(t, ask, plan, applied),
      navigate: (href) => void navigate({ href }),
      reopen,
      onApplied,
      hooks,
    })
    hooks?.onConfirmed?.()
  }
}
