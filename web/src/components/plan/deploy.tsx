import { useNavigate } from "@tanstack/react-router"
import { useEffect, useRef, useState } from "react"

import { toProblem, type Problem } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { carryOut } from "@/components/plan/outcome"
import { usePlanner, type PlanAsk } from "@/components/plan/planner"
import type { OnApplied } from "@/components/plan/shell"
import { useI18n, useT } from "@/i18n"
import { needsDecision } from "@/model/deploy"

/**
 * Deploys what a form asks for without a review: the server plans it, and exactly the writes of
 * that plan are applied. A refused plan is `refusal`, for the form to show. A plan with something
 * to decide opens its review (`dialog`), and nothing is written until the person confirms.
 */
export function useDeploy(
  project: string,
  onDeployed: () => void,
  /** What must follow the apply even when the person left the form. */
  always?: OnApplied,
) {
  const t = useT()
  const { locale } = useI18n()
  const navigate = useNavigate()
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  // Someone who left the form meanwhile stays where they are.
  const onApplied: OnApplied = (plan) => {
    always?.(plan)
    if (mounted.current) onDeployed()
  }
  const planner = usePlanner(project, onApplied, true)
  const [deploying, setDeploying] = useState(false)
  const [refusal, setRefusal] = useState<Problem>()

  /** Why it was refused, if it was. */
  const deploy = async (ask: PlanAsk): Promise<Problem | undefined> => {
    setRefusal(undefined)
    setDeploying(true)
    try {
      const plan = await zeabur.planProject(project, { changes: ask.changes })
      if (needsDecision(plan)) planner.reopen(ask, undefined, plan)
      else
        await carryOut({
          project,
          plan,
          ask,
          t,
          locale,
          view: ask.view,
          navigate: (href) => void navigate({ href }),
          reopen: planner.reopen,
          onApplied,
        })
    } catch (error) {
      const problem = toProblem(error)
      setRefusal(problem)
      return problem
    } finally {
      setDeploying(false)
    }
    return undefined
  }
  return { deploy, deploying, refusal, dialog: planner.dialog }
}
