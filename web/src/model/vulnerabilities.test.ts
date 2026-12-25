import { expect, test } from "bun:test"

import { countsOf, occurring, worstOf } from "@/model/vulnerabilities"

test("findings are counted by severity, the most serious first", () => {
  const counts = countsOf([
    { severity: "MEDIUM" },
    { severity: "CRITICAL" },
    { severity: "MEDIUM" },
  ])
  expect(counts).toEqual({ critical: 1, high: 0, medium: 2, low: 0, unknown: 0 })
  expect(occurring(counts)).toEqual(["critical", "medium"])
})

test("a serious secret counts more than mild vulnerabilities", () => {
  const mild = countsOf([{ severity: "LOW" }])
  expect(worstOf(mild, countsOf([{ severity: "HIGH" }]))).toBe("high")
  expect(worstOf(countsOf([]), countsOf([]))).toBeUndefined()
})
