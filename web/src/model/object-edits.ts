// The objects a person edits as YAML before one review of them all.
import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries"
import { sameRef, type Ref } from "@/lib/objects"
import { documentsOf, lineOf } from "@/model/create"
import { isWarning, type YamlProblem } from "@/model/yaml-check"

export interface ObjectEdit {
  key: string
  address: ObjectAddress
  apiVersion: string
  ref: Ref
  /** What the cluster held when the edit began: the server keeps what others change after it. */
  base: string
  text: string
}

const groupOf = (apiVersion: string) =>
  apiVersion.includes("/") ? apiVersion.slice(0, apiVersion.indexOf("/")) : ""

export type Edits = Readonly<Record<string, ObjectEdit>>

/** `edits` with this one, or without it when it changes nothing. */
export function withEdit(edits: Edits, edit: ObjectEdit): Edits {
  const { [edit.key]: _, ...others } = edits
  return edit.text === edit.base ? others : { ...others, [edit.key]: edit }
}

/** The edits that an apply refused part way did not write. */
export const remaining = (
  edits: Edits,
  applied: readonly Pick<Schemas.AppliedObject, "apiVersion" | "kind" | "name">[],
): Edits =>
  Object.fromEntries(
    Object.entries(edits).filter(
      ([, { ref }]) =>
        !applied.some((a) =>
          sameRef({ group: groupOf(a.apiVersion), kind: a.kind, name: a.name }, ref),
        ),
    ),
  )

/** The edits after `written` were applied: one that the person went on with meanwhile starts from
 * what was written. */
export function withoutWritten(edits: Edits, written: readonly ObjectEdit[]): Edits {
  let left = edits
  for (const { key, text } of written) {
    const edit = left[key]
    if (edit) left = withEdit(left, { ...edit, base: text })
  }
  return left
}

export const errorIn = (problems: readonly YamlProblem[] = []): YamlProblem | undefined =>
  problems.find((problem) => !isWarning(problem))

export const changesOf = (edits: readonly ObjectEdit[]): Schemas.Change[] =>
  edits.map(({ address: { group, version, resource, name }, base, text }) => ({
    op: "edit",
    resource: { group, version, resource },
    name,
    yaml: text,
    base,
  }))

/** The line of `text` that a refusal is about. */
export function refusedLine(text: string, at: Schemas.ProblemAt): number {
  if (at.line) return at.line
  const [document] = documentsOf(text)
  return document ? lineOf(document, at.field ?? undefined) : 1
}
