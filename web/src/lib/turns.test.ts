import { expect, test } from "bun:test"

import { turns } from "@/lib/turns"

test("only the last choice is current", () => {
  const choose = turns()
  const first = choose()
  expect(first()).toBe(true)
  const second = choose()
  expect(first()).toBe(false)
  expect(second()).toBe(true)
})
