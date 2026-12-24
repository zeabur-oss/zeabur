// The shell's plan dialog, for a review a toast asks for after its page has gone (planner.tsx), and
// the outcome of an apply that stopped part way, whose page may have gone too.
// Its own module, so the shell carries this and not the planner.
import { lazy, Suspense } from "react"

import { PlanDialogPending } from "@/components/plan/pending"
import { current, fallback, stopped } from "@/components/plan/shell"

const PlanDialog = lazy(() =>
  import("@/components/plan/plan-dialog").then((m) => ({ default: m.PlanDialog })),
)
const StoppedDialog = lazy(() =>
  import("@/components/plan/stopped").then((m) => ({ default: m.StoppedDialog })),
)

/** Mounted once in the shell: the plan dialog a toast reopens when its page is gone. */
export function PlanFallback() {
  const open = current.useValue()
  const outcome = stopped.useValue()
  if (outcome)
    return (
      <Suspense fallback={null}>
        <StoppedDialog stopped={outcome} onClose={() => stopped.set(null)} />
      </Suspense>
    )
  if (!open) return null
  return (
    <Suspense fallback={<PlanDialogPending title={open.ask.title} onClose={fallback.close} />}>
      <PlanDialog
        key={open.attempt}
        project={open.project}
        ask={open.ask}
        reviewed={open.reviewed}
        uncertain={open.uncertain}
        onClose={fallback.close}
        onApplied={open.onApplied}
        reopen={(ask, reviewed) =>
          fallback.open(open.project, ask, reviewed, { onApplied: open.onApplied })
        }
      />
    </Suspense>
  )
}
