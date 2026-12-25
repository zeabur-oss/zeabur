import { describe, expect, test } from "bun:test"

import {
  activityTone,
  entryTone,
  logTone,
  reachHealth,
  severity,
  warningTone,
  worstOf,
} from "@/model/severity"

describe("red: not doing its job and won't recover without someone acting", () => {
  test("a failed run", () => {
    expect(severity.runFailed).toBe("fail")
  })

  test("a domain nobody reaches", () => {
    expect(reachHealth.unreachable).toBe("fail")
  })

  test("a certificate that failed", () => {
    expect(severity.certificateFailed).toBe("fail")
  })

  test("an error log line", () => {
    expect(logTone.error).toBe("fail")
  })
})

describe("amber: still serving, but degraded or needs attention soon", () => {
  test("a Kubernetes Warning event", () => {
    expect(entryTone.warning).toBe("warn")
    expect(severity.warningEvent).toBe("warn")
  })

  test("a restart while it runs now", () => {
    expect(entryTone.termination).toBe("warn")
  })

  test("DNS that points elsewhere", () => {
    expect(reachHealth.elsewhere).toBe("warn")
  })

  test("a warning log line", () => {
    expect(logTone.warn).toBe("warn")
  })
})

describe("neutral: on its way", () => {
  test("issuing a certificate", () => {
    expect(reachHealth.issuing).toBe("progress")
  })
})

describe("one mark per row", () => {
  test("a group takes its worst member's tone", () => {
    expect(worstOf(["ok", "warn", "idle"])).toBe("warn")
    expect(worstOf(["ok", "fail", "warn"])).toBe("fail")
    expect(worstOf(["ok", "idle"])).toBe("ok")
  })
})

describe("Warning events by what they say", () => {
  test("a crash loop or an image that cannot be pulled is red", () => {
    expect(warningTone("crashLoop")).toBe("fail")
    expect(warningTone("imagePull")).toBe("fail")
  })

  test("waiting for a node is red only past the allowance, which the service's health says", () => {
    const missing = "unschedulable.claimMissing"
    expect(warningTone(missing, "fail")).toBe("fail")
    expect(warningTone(missing, "progress")).toBe("warn")
    expect(warningTone("unschedulable", "fail")).toBe("fail")
  })

  test("a crash loop of a service that works again is amber", () => {
    expect(warningTone("crashLoop", "ok")).toBe("warn")
  })

  test("other warnings stay amber", () => {
    expect(warningTone("probe", "fail")).toBe("warn")
    expect(warningTone("other")).toBe("warn")
  })
})

test("an activity entry shows as bad as the server says, and a change by its kind", () => {
  expect(activityTone({ kind: "termination", severity: "fail" })).toBe("fail")
  expect(activityTone({ kind: "warning", severity: "warn" })).toBe("warn")
  expect(activityTone({ kind: "release" })).toBe("brand")
})
