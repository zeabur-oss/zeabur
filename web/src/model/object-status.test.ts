import { describe, expect, test } from "bun:test"

import { conditionHealth, statusParts } from "@/model/object-status"

describe("statusParts", () => {
  test("a Deployment: conditions apart, counts as pairs", () => {
    const parts = statusParts({
      availableReplicas: 2,
      conditions: [{ type: "Available", status: "True", reason: "MinimumReplicasAvailable" }],
      observedGeneration: 4,
      replicas: 2,
    })
    expect(parts.conditions.map((c) => c.type)).toStrictEqual(["Available"])
    expect(parts.fields).toStrictEqual([
      ["availableReplicas", "2"],
      ["observedGeneration", "4"],
      ["replicas", "2"],
    ])
    expect(parts.nested).toBeUndefined()
  })

  test("a claim: phase first, short lists and maps on one line", () => {
    const parts = statusParts({
      accessModes: ["ReadWriteOnce"],
      capacity: { storage: "1Gi" },
      phase: "Bound",
    })
    expect(parts.fields).toStrictEqual([
      ["phase", "Bound"],
      ["accessModes", "ReadWriteOnce"],
      ["capacity.storage", "1Gi"],
    ])
  })

  test("what does not fit on a line is kept for YAML; empty values are left out", () => {
    const parts = statusParts({
      loadBalancer: {},
      containerStatuses: [{ name: "web", ready: true }],
      conditions: [{ lastProbeTime: null }],
    })
    expect(parts.fields).toStrictEqual([])
    expect(parts.conditions).toStrictEqual([])
    expect(Object.keys(parts.nested ?? {})).toStrictEqual(["containerStatuses", "conditions"])
  })

  test("no status", () => {
    expect(statusParts(undefined)).toStrictEqual({ conditions: [], fields: [] })
  })
})

describe("conditionHealth", () => {
  test("by what the condition means", () => {
    expect(conditionHealth({ type: "Available", status: "True" })).toBe("ok")
    expect(conditionHealth({ type: "Available", status: "False" })).toBe("warn")
    expect(conditionHealth({ type: "ReplicaFailure", status: "True" })).toBe("warn")
    expect(conditionHealth({ type: "DiskPressure", status: "False" })).toBe("ok")
    expect(conditionHealth({ type: "Ready", status: "Unknown" })).toBe("idle")
  })

  test("the condition the server names as the failure is not healthy", () => {
    const completed = { type: "Completed", status: "True" }
    expect(conditionHealth(completed, "Completed")).toBe("warn")
    expect(conditionHealth(completed, null)).toBe("ok")
  })

  test("kstatus: Reconciling is in progress and Stalled fails", () => {
    expect(conditionHealth({ type: "Reconciling", status: "True" })).toBe("progress")
    expect(conditionHealth({ type: "Stalled", status: "True" })).toBe("warn")
  })
})
