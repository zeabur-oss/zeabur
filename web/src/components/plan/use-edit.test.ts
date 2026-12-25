import { expect, test } from "bun:test"

import { edited, editAfter } from "@/components/plan/use-edit"

test("an edit keeps what it changed from, and going back to it is no edit", () => {
  const on = edited({ before: false, value: false }, true)
  expect(on).toEqual({ before: false, value: true })
  expect(edited(on ?? { before: true, value: true }, false)).toBeUndefined()
})

test("once a value is applied, only what was entered since is an edit, against that value", () => {
  expect(editAfter({ before: 2, value: 3 }, 3)).toBeUndefined()
  expect(editAfter({ before: 2, value: 5 }, 3)).toEqual({ before: 3, value: 5 })
  expect(editAfter({ before: 2, value: 2 }, 3)).toEqual({ before: 3, value: 2 })
})
