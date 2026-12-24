import { useState } from "react"

import { toProblem, type Problem } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { isRefusal } from "@/components/refused"
import type { SecretState } from "@/routes/service/variable-sources"

/** The values of the Secrets `names` that the person asked to see. They never go into the query
 * cache or storage. */
export function useSecretValues(project: string, names: readonly string[], listRefused: boolean) {
  const [secrets, setSecrets] = useState<Record<string, SecretState>>({})

  const show = async (name: string) => {
    setSecrets((previous) => ({ ...previous, [name]: { pending: true } }))
    try {
      const answer = await zeabur.revealSecret(project, name, { cache: "no-store" })
      // Being let in once means the earlier refusals no longer hold.
      setSecrets((previous) => ({
        ...Object.fromEntries(
          Object.entries(previous).filter(([, s]) => !(s.problem && isRefusal(s.problem))),
        ),
        [name]: { values: answer.values },
      }))
    } catch (error) {
      setSecrets((previous) => ({ ...previous, [name]: { problem: toProblem(error) } }))
    }
  }
  const hide = (name: string) =>
    setSecrets((previous) =>
      Object.fromEntries(Object.entries(previous).filter(([other]) => other !== name)),
    )

  const problems = names
    .map((name) => secrets[name]?.problem)
    .filter((problem): problem is Problem => problem !== undefined)
  const refusal = problems.find(isRefusal)
  return {
    names,
    states: secrets,
    show: (name: string) => void show(name),
    hide,
    hideAll: () => setSecrets({}),
    showAll: () => {
      for (const name of names) if (!secrets[name]?.values) void show(name)
    },
    anyShown: names.some((name) => secrets[name]?.values),
    pending: names.some((name) => secrets[name]?.pending),
    /** Without the right to read Secrets, nothing offers to show their values. */
    locked: listRefused || refusal !== undefined,
    refusal,
    failures: problems.filter((problem) => !isRefusal(problem)),
  }
}

export type SecretValues = ReturnType<typeof useSecretValues>
