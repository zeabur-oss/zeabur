import { useState } from "react"

interface Edit<Value> {
  before: Value
  value: Value
}

/** The edit after `next` is entered over it: none once a plain value is back to what it was. */
export const edited = <Value>({ before }: Edit<Value>, next: Value): Edit<Value> | undefined =>
  Object.is(next, before) ? undefined : { before, value: next }

/** What is left of an edit once `applied` is in the cluster: what was entered since. */
export const editAfter = <Value>(
  edit: Edit<Value> | undefined,
  applied: Value,
): Edit<Value> | undefined => edit && edited({ before: applied, value: applied }, edit.value)

/** A setting as the person edits it. It follows the cluster until the first edit, which is then
 * against what the person saw. */
export function useEdit<Value>(now: Value) {
  const [edit, setEdit] = useState<Edit<Value>>()
  const shown = edit ?? { before: now, value: now }
  return {
    ...shown,
    set: (next: Value) => setEdit(edited(shown, next)),
    /** The value shown is applied. */
    applied: () => setEdit((edit) => editAfter(edit, shown.value)),
    /** Follows the cluster again, once the edit is saved. */
    reset: () => setEdit(undefined),
  }
}
