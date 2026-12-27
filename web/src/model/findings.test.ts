import { describe, expect, test } from "bun:test"

import { findingsOf, firstOf, healthOf, sourceState } from "@/model/findings"
import { falcoAlert } from "@/test/fixtures"

const vulnerability = {
  id: "CVE-2023-38545",
  package: "libcurl",
  installedVersion: "8.3.0",
  title: "Heap overflow",
  severity: "CRITICAL" as const,
  container: "web",
}
const secret = {
  title: "AWS key",
  file: "/app/.env",
  severity: "HIGH" as const,
  container: "web",
}

const none = findingsOf([], undefined)
const alerted = findingsOf([falcoAlert({ severity: "info" }), falcoAlert({ severity: "medium" })], {
  vulnerabilities: [vulnerability],
  secrets: [secret],
})

test("the counts of a service's own page are the ones the cluster's list has", () => {
  expect(alerted.alerts).toEqual({ count: 2, recent: true, severity: "medium" })
  expect(alerted.vulnerabilities.critical).toBe(1)
  expect(alerted.secrets.high).toBe(1)
  expect(none.alerts).toBeUndefined()
})

test("the worst finding of all kinds decides", () => {
  expect(healthOf(none)).toBeUndefined()
  expect(healthOf(alerted)).toBe("fail")
  // It happened, so it is never less than a warning.
  expect(healthOf(findingsOf([falcoAlert({ severity: "info" })], undefined))).toBe("warn")
})

test("what happened comes before a secret, and a secret before a vulnerability", () => {
  const { vulnerabilities, secrets } = alerted
  expect(firstOf(alerted, 1)).toBe("behavior")
  expect(firstOf({ vulnerabilities, secrets }, 1)).toBe("secrets")
  expect(firstOf({ vulnerabilities, secrets: none.secrets }, 1)).toBe("fix")
  expect(firstOf({ vulnerabilities, secrets: none.secrets }, 0)).toBe("noFix")
  expect(firstOf(none, 0)).toBeUndefined()
})

test("what it did more than 7 days ago comes last, and is no warning", () => {
  const old = falcoAlert({ severity: "critical", recent: false })
  const only = findingsOf([old], undefined)
  expect(firstOf(only, 0)).toBe("behavior")
  expect(healthOf(only)).toBe("idle")
  expect(firstOf({ ...alerted, alerts: only.alerts }, 1)).toBe("secrets")
  // The severity is of the ones that count.
  expect(findingsOf([old, falcoAlert({ severity: "low" })], undefined).alerts).toEqual({
    count: 2,
    recent: true,
    severity: "low",
  })
})

describe("what a source that found nothing says", () => {
  const status = (code: number) => ({ code, reason: "", message: "" })
  test("not installed, refused, partly read and read are four answers", () => {
    expect(sourceState({ error: status(404), errors: [] })).toBe("absent")
    expect(sourceState({ error: status(403), errors: [] })).toBe("unread")
    expect(sourceState({ errors: [status(403)] })).toBe("partial")
    expect(sourceState({ errors: [] })).toBe("read")
    expect(sourceState(undefined)).toBe("loading")
    expect(sourceState(undefined, true)).toBe("unread")
  })
})
