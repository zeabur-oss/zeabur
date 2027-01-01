// The edits of the Objects pages: they stay while the person goes from one object to the next, and
// one review applies them all.
import { useQueries, useQuery } from "@tanstack/react-query"
import { useMemo, useState } from "react"

import type { Problem, Schemas } from "@/api/client"
import { kindSchemaQuery, objectsQuery } from "@/api/queries/objects"
import { usePlanner } from "@/components/plan/planner"
import { useT, writeSentence, type Translate } from "@/i18n"
import type { KindSchema } from "@/model/kind-schema"
import {
  changesOf,
  errorIn,
  nothingHeld,
  refusedLine,
  withEdit,
  withoutEdit,
  withSettled,
  withoutWritten,
  writtenOf,
  type ObjectEdit,
  type Edits,
} from "@/model/object-edits"
import { checkYaml, type ObjectNames, type YamlProblem } from "@/model/yaml-check"
import { label } from "@/routes/objects/words"

const named = new Set(["Secret", "ConfigMap", "Service"])

/** The names a YAML may use of the project's Secrets, ConfigMaps and Services. */
function useObjectNames(project: string): ObjectNames {
  const { data } = useQuery(objectsQuery(project))
  return useMemo(
    () =>
      Object.fromEntries(
        (data?.items ?? [])
          .filter((k) => k.listed && named.has(k.kind) && (k.group === "" || k.group === "core"))
          .map((k) => [k.kind, k.items.map((o) => o.name)]),
      ),
    [data],
  )
}

/** Where the cluster refused an edit. */
export interface RefusedEdit {
  key: string
  line: number
  message: string
}

export function useObjectEdits(project: string) {
  const t = useT()
  const names = useObjectNames(project)
  const [{ edits, settled }, setHeld] = useState(nothingHeld)
  const [reviewed, setReviewed] = useState<ObjectEdit[]>([])
  /** Counts what sets the editor back to the cluster's text. */
  const [generation, setGeneration] = useState(0)

  const checked = Object.values(settled).filter(({ key }) => edits[key])
  const schemas = useQueries({
    queries: checked.map(({ apiVersion, ref }) => kindSchemaQuery(apiVersion, ref.kind)),
    combine: (answers) => answers.map(({ data }) => data as KindSchema | undefined),
  })
  const problems: Record<string, YamlProblem[]> = Object.fromEntries(
    checked.map(({ key, text }, i) => [key, checkYaml(text, schemas[i], names)]),
  )

  const clear = () => {
    setHeld(nothingHeld)
    setReviewed([])
  }
  const planner = usePlanner(project, undefined, true)
  const keepUnwritten = (written: ObjectEdit[]) =>
    setHeld((held) => ({
      edits: withoutWritten(held.edits, written),
      settled: withoutWritten(held.settled, written),
    }))
  /** What follows the review of `asked`. */
  const after = (asked: ObjectEdit[]) => ({
    onApplied: () => {
      keepUnwritten(asked)
      setReviewed([])
    },
    hooks: {
      where: (at: Schemas.ProblemAt) => {
        const edit = asked[at.change]
        return edit ? t("yaml.at", label(edit.ref), refusedLine(edit.text, at)) : ""
      },
      onFailed: ({ applied }: Problem) => keepUnwritten(writtenOf(asked, applied ?? [])),
    },
  })

  const list = Object.values(edits)
  const review = () => {
    setHeld((held) => ({ ...held, settled: held.edits }))
    // The last words may have been typed a moment ago, before they were checked.
    const isWrong = ({ key, text }: ObjectEdit) =>
      errorIn(settled[key]?.text === text ? problems[key] : checkYaml(text, undefined))
    if (list.some(isWrong)) return
    setReviewed(list)
    const [only] = list
    const title =
      list.length === 1 && only
        ? t("title.editYaml", label(only.ref))
        : t("objects.editMany", list.length)
    planner.plan({ title, changes: changesOf(list) }, after(list))
  }

  return {
    names,
    edits,
    list,
    problems,
    generation,
    /** Whether what was found is about the text as it is now. */
    isSettled: (key: string) => settled[key]?.text === edits[key]?.text,
    change: (edit: ObjectEdit) =>
      setHeld((held) => ({ ...held, edits: withEdit(held.edits, edit) })),
    settle: (edit: ObjectEdit) => setHeld((held) => withSettled(held, edit)),
    drop: (key: string) => setHeld((held) => withoutEdit(held, key)),
    discard: () => {
      clear()
      setGeneration((n) => n + 1)
    },
    review,
    refused: refusedEdit(t, planner.refusal, reviewed, edits),
    dialog: planner.dialog,
  }
}

export type ObjectEdits = ReturnType<typeof useObjectEdits>

/** The refused edit, until its text changes. */
function refusedEdit(
  t: Translate,
  refusal: Schemas.Problem | undefined,
  reviewed: readonly ObjectEdit[],
  edits: Edits,
): RefusedEdit | undefined {
  const at = refusal?.at
  const edit = at && reviewed[at.change]
  if (!edit || edits[edit.key]?.text !== edit.text) return undefined
  return {
    key: edit.key,
    line: refusedLine(edit.text, at),
    message: writeSentence(t, refusal.summary) ?? refusal.detail ?? refusal.title,
  }
}
