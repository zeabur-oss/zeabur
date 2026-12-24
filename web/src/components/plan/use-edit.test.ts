import { expect, test } from "bun:test"

import { edited } from "@/components/plan/use-edit"

test("an edit keeps what it changed from, and going back to it is no edit", () => {
  const on = edited({ before: false, value: false }, true)
  expect(on).toEqual({ before: false, value: true })
  expect(edited(on ?? { before: true, value: true }, false)).toBeUndefined()
})
