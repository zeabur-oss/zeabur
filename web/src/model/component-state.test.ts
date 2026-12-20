import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { needOf, rankOf, updateOf } from "@/model/component-state"

const installed = (over: Partial<Schemas.Installation> = {}): Schemas.Installation => ({
  component: "cloudnative-pg",
  displayName: "CloudNativePG",
  running: true,
  source: "zeabur",
  version: "1.25.4",
  tested: "1.27.1",
  upgrade: "current",
  ...over,
})

describe("needOf", () => {
  test("a component that is not installed needs nothing", () => {
    expect(needOf(undefined, false)).toBeUndefined()
  })

  test("a failing component needs a look before anything else", () => {
    expect(needOf(installed({ outdated: true, upgrade: "behind-minor" }), true)).toBe("down")
  })

  test("steps not started, objects out of date or a HelmChart to move are changes to apply", () => {
    expect(needOf(installed({ unstarted: ["cnpg"] }), false)).toBe("apply")
    expect(needOf(installed({ outdated: true }), false)).toBe("apply")
    expect(needOf(installed({ helmCharts: ["cloudnative-pg"] }), false)).toBe("apply")
  })

  test("a component Zeabur installed behind the tested version needs an update", () => {
    expect(needOf(installed({ upgrade: "behind-major" }), false)).toBe("update")
  })

  test("a component K3s or Helm manages is never offered an update", () => {
    expect(needOf(installed({ source: "k3s", upgrade: "behind-minor" }), false)).toBeUndefined()
    expect(needOf(installed({ source: "helm", upgrade: "behind-minor" }), false)).toBeUndefined()
  })

  test("a current component needs nothing", () => {
    expect(needOf(installed(), false)).toBeUndefined()
  })
})

describe("updateOf", () => {
  test("names the version the catalog tested", () => {
    expect(updateOf(installed({ upgrade: "behind-patch" }))).toBe("1.27.1")
  })

  test("is absent when the catalog pins no version", () => {
    expect(updateOf(installed({ upgrade: "behind-patch", tested: null }))).toBeUndefined()
  })
})

test("failing cards sort before changes, updates and the rest", () => {
  const sorted = [undefined, "update", "down", "apply"] as const
  expect([...sorted].sort((a, b) => rankOf(a) - rankOf(b))).toEqual([
    "down",
    "apply",
    "update",
    undefined,
  ])
})
