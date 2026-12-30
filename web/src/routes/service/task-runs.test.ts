import { expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { runReadHint } from "@/routes/service/task-runs"

test("a missing run list explains whether starting now would replace the active run", () => {
  const t = translator(en)
  expect(runReadHint(t, "replace", false)).toContain("stops")
  expect(runReadHint(t, "forbid", true)).toContain("list jobs.batch")
})
