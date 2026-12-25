// The objects a person edits as YAML before one review of them all.
import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries"
import type { Ref } from "@/lib/objects"
import { documentsOf, lineOf } from "@/model/create"
import { isWarning, type YamlProblem } from "@/model/yaml-check"

export interface ObjectEdit {
  key: string
  address: ObjectAddress
  apiVersion: string
  ref: Ref
  /** What the cluster held when the edit began. */
  base: string
  text: string
}

export type Edits = Readonly<Record<string, ObjectEdit>>

/** `edits` with this one, or without it when it changes nothing. */
export function withEdit(edits: Edits, edit: ObjectEdit): Edits {
  const { [edit.key]: _, ...others } = edits
  return edit.text === edit.base ? others : { ...others, [edit.key]: edit }
}

/** The edits that an apply refused part way did not write. */
export const remaining = (edits: Edits, applied: readonly Pick<Ref, "kind" | "name">[]): Edits =>
  Object.fromEntries(
    Object.entries(edits).filter(
      ([, { ref }]) => !applied.some((a) => a.kind === ref.kind && a.name === ref.name),
    ),
  )

export const errorIn = (problems: readonly YamlProblem[] = []): YamlProblem | undefined =>
  problems.find((problem) => !isWarning(problem))

export const changesOf = (edits: readonly ObjectEdit[]): Schemas.Change[] =>
  edits.map(({ address: { group, version, resource, name }, text }) => ({
    op: "edit",
    resource: { group, version, resource },
    name,
    yaml: text,
  }))

/** The line of `text` that a refusal is about. */
export function refusedLine(text: string, at: Schemas.ProblemAt): number {
  if (at.line) return at.line
  const [document] = documentsOf(text)
  return document ? lineOf(document, at.field ?? undefined) : 1
}
