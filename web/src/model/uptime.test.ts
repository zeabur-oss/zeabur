import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { uptimeState } from "@/model/uptime"

const check = { object: { kind: "VMProbe", name: "shop" }, others: [] }
const measured = { step: 1800, history: [] }

describe("uptimeState", () => {
  test("a new check waits for its first result", () => {
    expect(uptimeState({}, { check })).toBe("waiting")
  })

  test("without a store, a running exporter or a recent check nothing is known", () => {
    const metricsError: Schemas.Status = {
      code: 404,
      reason: "NotFound",
      message: "no store",
    }
    expect(uptimeState({ metricsError }, { check })).toBe("unknown")
    expect(uptimeState({ health: "fail" }, { check })).toBe("unknown")
    expect(uptimeState({}, { check, measured })).toBe("unknown")
  })

  test("a result counts whoever wrote the check", () => {
    expect(uptimeState({}, { measured: { ...measured, up: false } })).toBe("down")
    expect(uptimeState({}, {})).toBe("off")
  })
})
