import type { ReactNode, RefObject } from "react"

import type { YamlEditorHandle } from "@/components/yaml-editor"
import { useT } from "@/i18n"
import { errorIn } from "@/model/object-edits"
import { correctionOf, type YamlProblem } from "@/model/yaml-check"
import type { ObjectEdits, RefusedEdit } from "@/routes/objects/edits"
import { label, problemWords } from "@/routes/objects/words"
import { Button } from "@zeabur-oss/design-system/components/button"
import { DraftBar } from "@zeabur-oss/design-system/components/draft-bar"

/** What the bar speaks of: a refusal first, then an error of the object shown, then one of another
 * object, then a warning. */
type Matter =
  | { type: "refused"; refused: RefusedEdit }
  | { type: "problem"; object: string; problem: YamlProblem; error: boolean }
  | { type: "ready" }

function matterOf(edits: ObjectEdits, shown: string): Matter {
  if (edits.refused) return { type: "refused", refused: edits.refused }
  const keys = [shown, ...edits.list.map(({ key }) => key).filter((key) => key !== shown)]
  for (const object of keys) {
    const problem = errorIn(edits.problems[object])
    if (problem) return { type: "problem", object, problem, error: true }
  }
  const [warning] = edits.problems[shown] ?? []
  return warning
    ? { type: "problem", object: shown, problem: warning, error: false }
    : { type: "ready" }
}

/** The changes that wait for a review, and what is wrong with them. */
export function EditBar({
  edits,
  objectKey,
  editor,
  onGoTo,
}: {
  edits: ObjectEdits
  objectKey: string
  editor: RefObject<YamlEditorHandle | undefined>
  onGoTo: (object: string, line: number) => void
}) {
  const t = useT()
  const [only] = edits.list
  if (!only) return null
  const count = edits.list.length
  const matter = matterOf(edits, objectKey)
  const bar = (
    title: ReactNode,
    action: ReactNode,
    more: { detail?: string; blocked?: string },
  ) => (
    <DraftBar
      label={title}
      {...more}
      actions={
        <>
          <Button variant="ghost" size="sm" onClick={edits.discard}>
            {t(count > 1 ? "draft.discardAll" : "draft.discard")}
          </Button>
          {action}
        </>
      }
    />
  )
  const goTo = (object: string, line: number) => (
    <Button size="sm" onClick={() => onGoTo(object, line)}>
      {t("yaml.goToLine", line)}
    </Button>
  )
  const review = (
    <Button size="sm" onClick={edits.review}>
      {t("draft.review")}
    </Button>
  )
  if (matter.type === "refused") {
    const { key, line, message } = matter.refused
    return bar(t("yaml.lineIs", line, t("yaml.refused")), goTo(key, line), { blocked: message })
  }
  if (matter.type === "ready") {
    return bar(t("objects.editedCount", count), review, {
      detail: t(
        "common.list",
        edits.list.map(({ ref }) => label(ref)),
      ),
    })
  }
  const { object, problem, error } = matter
  const { is, hint } = problemWords(t, problem)
  const title = t("yaml.lineIs", problem.line, is)
  // It stops no review, and may be older than the edits, so the count stays.
  if (!error) return bar(t("objects.editedCount", count), review, { blocked: title })
  if (object !== objectKey) {
    const ref = edits.edits[object]?.ref
    return bar(ref ? t("objects.errorIn", label(ref)) : title, goTo(object, problem.line), {
      blocked: title,
    })
  }
  const correction = correctionOf(problem)
  if (!correction) return bar(title, goTo(object, problem.line), { blocked: hint })
  return bar(
    title,
    <Button
      size="sm"
      // The place is known for the text as it was checked.
      disabled={!edits.isSettled(object)}
      onClick={() => editor.current?.correct(problem.from, problem.to, correction)}
    >
      {t("yaml.replaceWith", correction)}
    </Button>,
    { blocked: hint },
  )
}
