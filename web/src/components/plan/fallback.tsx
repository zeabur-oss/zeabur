// The shell's plan dialog, for a review a toast asks for after its page has gone (planner.tsx).
// Its own module, so the shell carries this and not the planner.
import { lazy, Suspense } from "react"

import { PlanDialogPending } from "@/components/plan/pending"
import { store } from "@/lib/stores"
import type { PlanAsk } from "@/components/plan/planner"
import type { Reviewed } from "@/components/plan/replan"

const PlanDialog = lazy(() =>
  import("@/components/plan/plan-dialog").then((m) => ({ default: m.PlanDialog })),
)

export interface Open {
  project: string
  ask: PlanAsk
  /** A new plan each time, also for the same ask. */
  attempt: number
  /** The plan an apply refused because the project moved on since. */
  reviewed?: Reviewed
}

let attempts = 0
export const next = (project: string, ask: PlanAsk, reviewed?: Reviewed): Open => ({
  project,
  ask,
  attempt: ++attempts,
  reviewed,
})

const current = store<Open | null>(null)

export const fallback = {
  open: (project: string, ask: PlanAsk, reviewed?: Reviewed) =>
    current.set(next(project, ask, reviewed)),
  close: () => current.set(null),
}

/** Mounted once in the shell: the plan dialog a toast reopens when its page is gone. */
export function PlanFallback() {
  const open = current.useValue()
  if (!open) return null
  return (
    <Suspense fallback={<PlanDialogPending title={open.ask.title} onClose={fallback.close} />}>
      <PlanDialog
        key={open.attempt}
        project={open.project}
        ask={open.ask}
        reviewed={open.reviewed}
        onClose={fallback.close}
        reopen={(ask, reviewed) => fallback.open(open.project, ask, reviewed)}
      />
    </Suspense>
  )
}
