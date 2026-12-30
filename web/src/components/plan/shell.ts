// What the shell's plan dialog shows (fallback.tsx). Its own module, so asking for the dialog does
// not load it.
import type { Schemas } from "@/api/client"
import { store } from "@/lib/stores"
import type { PlanAsk, PlanHooks } from "@/components/plan/planner"
import type { Reviewed } from "@/components/plan/replan"
import type { Stopped } from "@/components/plan/stopped"

/** What the page that asked does once `plan` is applied. */
export type OnApplied = (plan: Pick<Schemas.PlanResponse, "objects">) => void

export interface Open {
  project: string
  ask: PlanAsk
  /** A new plan each time, also for the same ask. */
  attempt: number
  /** The plan an apply refused because the project moved on since. */
  reviewed?: Reviewed
  /** A draft already read this plan. */
  initial?: Schemas.PlanResponse
  /** The write of that plan whose answer was lost. */
  uncertain?: Schemas.AppliedObject
  /** What the page that asked does once the change is applied, as it was when it asked. */
  onApplied?: OnApplied
  hooks?: PlanHooks
}

/** What follows a plan, wherever it shows. */
export type After = Pick<Open, "uncertain" | "onApplied" | "hooks">

/** What follows the plan made again: the lost answer was said once. */
export const afterOf = ({ onApplied, hooks }: Open): After => ({ onApplied, hooks })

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
