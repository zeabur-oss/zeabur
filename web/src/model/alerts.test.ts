import { describe, expect, test } from "bun:test"

import { alertsOf, behaviorOf, hasNews } from "@/model/alerts"
import { falcoAlert } from "@/test/fixtures"

test("a service has the alerts the server names it in, not those of a pod with a like name", () => {
  const web = { apiVersion: "apps/v1", kind: "Deployment" as const, name: "web" }
  const mine = falcoAlert({ pod: "web-1", workload: web })
  const alerts = [
    mine,
    falcoAlert({ pod: "web-2", workload: { ...web, kind: "StatefulSet" as const } }),
    falcoAlert({ pod: "web-3" }),
  ]
  expect(alertsOf(alerts, { kind: "Deployment", name: "web" })).toEqual([mine])
})

test("a rule Zeabur has no words for has none, whatever it is called", () => {
  expect(behaviorOf("Terminal shell in container")).toBe("terminal")
  expect(behaviorOf("My own rule")).toBeUndefined()
  expect(behaviorOf("toString")).toBeUndefined()
})

describe("whether a reading of the reports has news", () => {
  const gap = { code: 422, reason: "Invalid", message: "results is not set" }
  test("alerts, or fields that did not read, but not an empty reading", () => {
    expect(hasNews({ items: [], errors: [] })).toBe(false)
    expect(hasNews({ items: [falcoAlert()], errors: [] })).toBe(true)
    expect(hasNews({ items: [], errors: [gap] })).toBe(true)
  })
})
