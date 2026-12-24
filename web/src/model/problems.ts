import type { Schemas } from "@/api/client"
import { writeSentence, type Translate } from "@/i18n"

/** The cause as one sentence for every service the problem is about. */
export function problemCause(
  t: Translate,
  { diagnosis: { cause }, services, namesOne }: Schemas.ListedProblem,
) {
  if (services.length < 2) return writeSentence(t, cause)
  if (namesOne)
    return t("common.sentences", [writeSentence(t, cause), t("problems.same", services.length - 1)])
  return writeSentence(t, {
    ...cause,
    params: { ...cause.params, container: t("attention.eachOne") },
  })
}
