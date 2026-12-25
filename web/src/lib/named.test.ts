import { expect, test } from "bun:test"

import { named } from "@/lib/named"

test("a name that is gone gives nothing, not the first item", () => {
  const pick = (name?: string) => named(["web-1", "web-2"], name, (pod) => pod)
  expect(pick("web-2")).toBe("web-2")
  expect(pick()).toBe("web-1")
  expect(pick("web-9")).toBeUndefined()
})
