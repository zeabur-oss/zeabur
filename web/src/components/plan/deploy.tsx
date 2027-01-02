import { useEffect, useRef, useState } from "react"

import type { Problem } from "@/api/client"
import { usePlanner, type PlanAsk } from "@/components/plan/planner"
import type { OnApplied } from "@/components/plan/shell"

/** A planner for a form that shows a refused plan itself (`refusal`). */
export function useDeploy(
  project: string,
  onDeployed: () => void,
  /** What must follow the apply even when the person left the form. */
  always?: OnApplied,
) {
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const planner = usePlanner(
    project,
    (plan) => {
      always?.(plan)
      // Someone who left the form meanwhile stays where they are.
      if (mounted.current) onDeployed()
    },
    true,
  )
  const [refusal, setRefusal] = useState<Problem>()
  /** Why it was refused, if it was. */
  const deploy = async (ask: PlanAsk): Promise<Problem | undefined> => {
    setRefusal(undefined)
    if (ask.yaml) {
      planner.plan(ask)
      return undefined
    }
    const problem = await planner.send(ask)
    setRefusal(problem)
    return problem
  }
  return { deploy, deploying: planner.planning, refusal, dialog: planner.dialog }
}
