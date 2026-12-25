import { expect, test } from "bun:test"

import { countsOf, missedIn, occurring, worstOf } from "@/model/vulnerabilities"

test("findings are counted by severity, the most serious first", () => {
  const counts = countsOf([
    { severity: "MEDIUM" },
    { severity: "CRITICAL" },
    { severity: "MEDIUM" },
  ])
  expect(counts).toEqual({ critical: 1, high: 0, medium: 2, low: 0, unknown: 0 })
  expect(occurring(counts)).toEqual(["critical", "medium"])
})

test("what was not checked is said until every container was", () => {
  const none = {
    id: "",
    vulnerabilities: [],
    secrets: [],
    errors: [],
    unscanned: [],
    complete: false,
  }
  const scannedAt = "2026-12-25T00:00:00Z"
  const refused = { apiVersion: "v1", kind: "Status", reason: "Forbidden", message: "", code: 403 }
  expect(missedIn({ ...none, error: refused })).toBe("unread")
  expect(missedIn({ ...none, errors: [refused], scannedAt })).toBe("partly")
  expect(missedIn({ ...none, unscanned: ["web"] })).toBe("notScanned")
  expect(missedIn({ ...none, unscanned: ["proxy"], scannedAt })).toBe("unscanned")
  expect(missedIn({ ...none, complete: true, scannedAt })).toBeUndefined()
})

test("a serious secret counts more than mild vulnerabilities", () => {
  const mild = countsOf([{ severity: "LOW" }])
  expect(worstOf(mild, countsOf([{ severity: "HIGH" }]))).toBe("high")
  expect(worstOf(countsOf([]), countsOf([]))).toBeUndefined()
})
