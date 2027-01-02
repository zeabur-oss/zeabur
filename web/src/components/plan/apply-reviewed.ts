import { useNavigate } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { carryOut, type Confirmed } from "@/components/plan/outcome"
import type { PlanAsk } from "@/components/plan/planner"
import type { After } from "@/components/plan/shell"
import { useI18n, useT } from "@/i18n"
import { destinationOf } from "@/model/destination"

/** Applies the plan that was read, in the dialog, the bar or by the server's answer. */
export function useApplyReviewed(project: string, reopen: Confirmed["reopen"]) {
  const t = useT()
  const { locale } = useI18n()
  const navigate = useNavigate()
  return async (
    ask: PlanAsk,
    plan: Schemas.PlanResponse,
    { onApplied, hooks }: After,
    toast?: Confirmed["toast"],
  ) => {
    hooks?.onConfirmed?.()
    await carryOut({
      project,
      plan,
      ask,
      t,
      locale,
      toast,
      view: ask.view ?? destinationOf(project, ask.changes, plan, ask.service),
      navigate: (href) => void navigate({ href }),
      reopen,
      onApplied,
      hooks,
    })
  }
}
