import { expect, test } from "bun:test"

import { errorIn, refusedLine, remaining, withEdit, type ObjectEdit } from "@/model/object-edits"

const edit = (name: string, text: string): ObjectEdit => ({
  key: name,
  address: { group: "", version: "v1", resource: "configmaps", name },
  apiVersion: "v1",
  ref: { group: "", kind: "ConfigMap", name },
  base: "a: 1\n",
  text,
})

test("an object typed back to what it was is no change", () => {
  const edits = withEdit({}, edit("one", "a: 2\n"))
  expect(Object.keys(edits)).toEqual(["one"])
  expect(withEdit(edits, edit("one", "a: 1\n"))).toEqual({})
})

test("an apply refused part way leaves the edits it did not write", () => {
  const edits = withEdit(withEdit({}, edit("one", "a: 2\n")), edit("two", "a: 2\n"))
  expect(Object.keys(remaining(edits, [{ kind: "ConfigMap", name: "one" }]))).toEqual(["two"])
})

test("a refusal is shown at its line, or at the field it names", () => {
  const text = "kind: Deployment\nspec:\n  replicas: -1\n"
  expect(refusedLine(text, { change: 0, field: "spec.replicas" })).toBe(3)
  expect(refusedLine(text, { change: 0, line: 2 })).toBe(2)
  expect(refusedLine(text, { change: 0 })).toBe(1)
})

test("a warning does not stop a review", () => {
  const place = { line: 1, from: 0, to: 1 }
  const missing = { type: "missingObject", kind: "Secret", name: "keys", ...place } as const
  const unknown = { type: "unknown", field: "replica", ...place } as const
  expect(errorIn([missing])).toBeUndefined()
  expect(errorIn([missing, unknown])).toBe(unknown)
})
