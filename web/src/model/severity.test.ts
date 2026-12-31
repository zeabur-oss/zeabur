import { expect, test } from "bun:test"

import { worstOf } from "@/model/severity"

test("a group takes its worst member's tone", () => {
  expect(worstOf(["ok", "warn", "idle"])).toBe("warn")
  expect(worstOf(["ok", "fail", "warn"])).toBe("fail")
  expect(worstOf(["ok", "idle"])).toBe("ok")
})
