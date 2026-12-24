import { expect, test } from "bun:test"

import { renamed } from "@/model/rename"

test("a blank name, or the default one, returns to the default", () => {
  expect(renamed("  Orders ", { fallback: "pg" })).toBe("Orders")
  expect(renamed("  ", { fallback: "pg" })).toBeUndefined()
  expect(renamed("pg", { fallback: "pg" })).toBeUndefined()
})
