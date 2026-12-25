import { useState } from "react"

import { useT } from "@/i18n"
import type { LocationProblem, ScheduleProblem } from "@/model/cluster-backups"

export const formBox = "flex flex-col gap-4"

/** A form's values and its problems. A problem shows on its field after the first submit. */
export function useCheckedForm<F, P extends LocationProblem | ScheduleProblem>(
  initial: F,
  problemsOf: (form: F) => P[],
) {
  const t = useT()
  const [form, setForm] = useState(initial)
  const [tried, setTried] = useState(false)
  const problems = problemsOf(form)
  const set = (patch: Partial<F>) => setForm((v) => ({ ...v, ...patch }))
  const error = (problem: P) =>
    tried && problems.includes(problem)
      ? [t(`clusterBackups.problem.${problem as LocationProblem | ScheduleProblem}`)]
      : []
  return { form, set, setTried, problems, error }
}
