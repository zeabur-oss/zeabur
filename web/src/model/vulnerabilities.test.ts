import { expect, test } from "bun:test"

import { countsOf, occurring } from "@/model/vulnerabilities"

test("findings are counted by severity, the most serious first", () => {
  const counts = countsOf([
    { severity: "MEDIUM" },
    { severity: "CRITICAL" },
    { severity: "MEDIUM" },
  ])
  expect(counts).toEqual({ critical: 1, high: 0, medium: 2, low: 0, unknown: 0 })
  expect(occurring(counts)).toEqual(["critical", "medium"])
})
