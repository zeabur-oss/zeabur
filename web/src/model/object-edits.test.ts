import { expect, test } from "bun:test"

import {
  changesOf,
  errorIn,
  nothingHeld,
  refusedLine,
  withEdit,
  withSettled,
  withoutWritten,
  writtenOf,
  type ObjectEdit,
} from "@/model/object-edits"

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

test("a text is checked once typing stopped at it, but not after it was discarded", () => {
  const typed = edit("one", "a: 2\n")
  const held = { edits: withEdit({}, typed), settled: {} }
  expect(withSettled(held, typed).settled).toEqual({ one: typed })
  expect(withSettled(nothingHeld, typed)).toEqual(nothingHeld)
})

test("an apply refused part way leaves the edits it did not write", () => {
  const asked = [edit("one", "a: 2\n"), edit("two", "a: 2\n")]
  const one = { apiVersion: "v1", kind: "ConfigMap", name: "one" }
  expect(writtenOf(asked, [one])).toEqual(asked.slice(0, 1))
  expect(writtenOf(asked, [{ ...one, apiVersion: "example.com/v1" }])).toEqual([])
  // "one" was typed on while the apply ran.
  const edits = withEdit(withEdit({}, edit("one", "a: 3\n")), edit("two", "a: 2\n"))
  const left = withoutWritten(edits, writtenOf(asked, [one]))
  expect(left).toEqual({
    one: { ...edit("one", "a: 3\n"), base: "a: 2\n" },
    two: edit("two", "a: 2\n"),
  })
})

test("what a person types while an apply runs stays, and starts from what was written", () => {
  const written = [edit("one", "a: 2\n"), edit("two", "a: 2\n")]
  const edits = withEdit(withEdit({}, edit("one", "a: 2\n")), edit("two", "a: 3\n"))
  const left = Object.values(withoutWritten(edits, written))
  expect(left).toEqual([{ ...edit("two", "a: 3\n"), base: "a: 2\n" }])
})

test("an edit is sent with what it began from", () => {
  expect(changesOf([edit("one", "a: 2\n")])).toEqual([
    {
      op: "edit",
      resource: { group: "", version: "v1", resource: "configmaps" },
      name: "one",
      yaml: "a: 2\n",
      base: "a: 1\n",
    },
  ])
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
