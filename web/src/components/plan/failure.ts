// Why an apply or a read did not work, for a toast. Its own module: the shell needs it, and not the
// sentences of every kind of change.
import type { Schemas } from "@/api/client"
import type { Locale, Translate } from "@/i18n"
import { problemText } from "@/model/problem"

interface Failure {
  title: string
  description?: string
  review: boolean
}

/** Reads only the problem's typed members and keyed sentences, never its English wording. */
export function failureOf(t: Translate, locale: Locale, problem: Schemas.Problem): Failure {
  // Refused because Helm, Argo CD or Flux would undo it (a 409): reviewing again cannot help.
  const tool = problem.managedBy
  if (tool)
    return {
      title: t("toast.managed", tool),
      description: tool === "Helm" ? t("toast.managedHelm") : t("toast.managedGit", tool),
      review: false,
    }
  const text = problemText(t, locale, problem)
  return {
    title: text.headline,
    description: t("common.sentences", [text.why, text.fix]),
    review: problem.kind === "changed",
  }
}
