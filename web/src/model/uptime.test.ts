import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { checkEvents, uptimeState } from "@/model/uptime"

const check = { object: { kind: "VMProbe", name: "shop" }, others: [] }
const measured = {}

describe("uptimeState", () => {
  test("a new check waits for its first result", () => {
    expect(uptimeState({}, { check })).toBe("waiting")
    expect(uptimeState({ historyUnavailable: "disabled-by-admin" }, { check })).toBe("unknown")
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

describe("checkEvents", () => {
  test("puts outages and gaps in one list, newest first, and one without a start last", () => {
    const events = checkEvents({
      outages: [
        { start: "2026-12-25T08:00:00Z" },
        { end: "2026-12-19T08:00:00Z", reason: { type: "timeout" } },
      ],
      unchecked: [{ start: "2026-12-22T08:00:00Z", end: "2026-12-22T09:00:00Z" }],
    })
    expect(events.map(({ kind, start }) => [kind, start])).toEqual([
      ["down", "2026-12-25T08:00:00Z"],
      ["unchecked", "2026-12-22T08:00:00Z"],
      ["down", undefined],
    ])
  })
})
