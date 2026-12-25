// What the shell's plan dialog shows (fallback.tsx). Its own module, so asking for the dialog does
// not load it.
import type { Schemas } from "@/api/client"
import { store } from "@/lib/stores"
import type { PlanAsk } from "@/components/plan/planner"
import type { Reviewed } from "@/components/plan/replan"
import type { Stopped } from "@/components/plan/stopped"

export interface Open {
  project: string
  ask: PlanAsk
  /** A new plan each time, also for the same ask. */
  attempt: number
  /** The plan an apply refused because the project moved on since. */
  reviewed?: Reviewed
  /** The write of that plan whose answer was lost. */
  uncertain?: Schemas.AppliedObject
  /** What the page that asked first does once the change is applied. */
  onApplied?: () => void
}

/** What a plan made after an apply that stopped keeps of it. */
export type After = Pick<Open, "uncertain" | "onApplied">

let attempts = 0
export const next = (project: string, ask: PlanAsk, reviewed?: Reviewed, after?: After): Open => ({
  project,
  ask,
  attempt: ++attempts,
  reviewed,
  ...after,
})

export const current = store<Open | null>(null)
export const stopped = store<Stopped | null>(null)

export const fallback = {
  open: (...asked: Parameters<typeof next>) => current.set(next(...asked)),
  close: () => current.set(null),
  stopped: (outcome: Stopped) => stopped.set(outcome),
}
