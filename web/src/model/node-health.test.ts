import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  diskShare,
  fillHealth,
  memoryPressure,
  memoryUsed,
  nodeFill,
  unreserved,
} from "@/model/node-health"
import { databaseFill, missingReason, volumeFill } from "@/model/volume-use"

const GiB = 2 ** 30

const disk = (capacity: number, available: number) => ({
  capacityBytes: capacity * GiB,
  availableBytes: available * GiB,
  usedBytes: (capacity - available) * GiB,
})

describe("fill", () => {
  test("a disk counts what is no longer free, including what the filesystem keeps back", () => {
    expect(diskShare(disk(40, 5))).toBe(0.875)
    expect(diskShare(null)).toBeUndefined()
    expect(diskShare({ capacityBytes: 0, availableBytes: 0, usedBytes: 0 })).toBeUndefined()
  })
})

const volume = (
  claim: string,
  capacity: number,
  available: number,
  health: Schemas.Health = "ok",
): Schemas.VolumeUsage => ({
  claim,
  health,
  capacityBytes: capacity * GiB,
  availableBytes: available * GiB,
  usedBytes: (capacity - available) * GiB,
})

const deployment = { kind: "Deployment", name: "web" } as const
const uploads = {
  name: "uploads",
  kind: "PersistentVolumeClaim",
  claimName: "uploads",
} as Schemas.Mount
const statefulSet = { kind: "StatefulSet", name: "db" } as const
const template = { name: "data", kind: "PersistentVolumeClaim", claimName: "data" } as Schemas.Mount

describe("a volume's fill", () => {
  test("nothing measured, nothing to say", () => {
    expect(volumeFill([], statefulSet, template)).toBeUndefined()
  })

  test("one claim: taken of capacity, with the server's health", () => {
    const fill = volumeFill([volume("uploads", 10, 2.4)], deployment, uploads)
    expect(fill).toMatchObject({ replicas: 1, health: "ok" })
    expect(fill?.takenBytes).toBeCloseTo(7.6 * GiB)
    expect(volumeFill([volume("uploads", 10, 1.4, "warn")], deployment, uploads)?.health).toBe(
      "warn",
    )
  })

  test("a StatefulSet's replicas: the fullest claim counts, others' claims do not", () => {
    const items = [
      volume("data", 10, 0),
      volume("data-db-0", 10, 8),
      volume("data-db-1", 10, 0.5, "fail"),
      volume("data-db-2", 10, 6),
      volume("data-dbx-0", 10, 0),
      volume("data-db-extra-0", 10, 0),
    ]
    const fill = volumeFill(items, statefulSet, template)
    expect(fill).toMatchObject({ claim: "data-db-1", replicas: 3, health: "fail" })
  })

  test("a Deployment's disk: only the claim it names, not a replica's of the same names", () => {
    const items = [volume("uploads", 10, 8), volume("uploads-web-0", 10, 0.5, "fail")]
    expect(volumeFill(items, deployment, uploads)).toMatchObject({ claim: "uploads", replicas: 1 })
  })

  test("a database: the fullest of the claims it owns, by their exact names", () => {
    const items = [
      volume("orders-1", 10, 8),
      volume("orders-2", 10, 1, "warn"),
      volume("orders-10", 10, 0),
    ]
    expect(databaseFill(items, ["orders-1", "orders-2"])).toMatchObject({
      claim: "orders-2",
      replicas: 2,
      health: "warn",
    })
    expect(databaseFill(items, [])).toBeUndefined()
  })

  test("a volume without a fill says why, never zero", () => {
    const fill = volumeFill([volume("uploads", 10, 2.4)], deployment, uploads)
    const refused = { error: { code: 403, reason: "Forbidden", message: "no" } }
    expect(missingReason({ items: [] }, [fill])).toBeUndefined()
    expect(missingReason({ items: [] }, [fill, undefined])).toBe("not-collected")
    expect(missingReason(refused, [undefined])).toBe("refused")
  })
})

describe("memory pressure", () => {
  const node = { conditions: [{ type: "MemoryPressure", status: "True" }] } as Schemas.NodeView
  test("pressure is the kubelet's condition when it is True", () => {
    expect(memoryPressure(node)).toBe(true)
    expect(
      memoryPressure({ ...node, conditions: [{ type: "MemoryPressure", status: "False" }] }),
    ).toBe(false)
    expect(memoryPressure({ ...node, conditions: [] })).toBe(false)
  })
})

describe("a node with a system reserve (#1854)", () => {
  const node = (requests: number, pressure: "True" | "False"): Schemas.NodeView =>
    ({
      capacity: { memory: `${10_000}Mi` },
      allocatable: { memory: `${6000}Mi` },
      usage: { memory: `${6060}Mi` },
      requests: { memory: `${requests}Mi` },
      conditions: [{ type: "MemoryPressure", status: pressure }],
    }) as Partial<Schemas.NodeView> as Schemas.NodeView

  test("use counts the system's processes, so it is over capacity, not allocatable", () => {
    expect(memoryUsed(node(3600, "False"))).toBeCloseTo(0.606)
  })

  test("the kubelet's pressure stands apart from both shares", () => {
    expect(memoryPressure(node(3600, "False"))).toBe(false)
    expect(memoryPressure(node(3600, "True"))).toBe(true)
    expect(memoryUsed(node(3600, "True"))).toBeCloseTo(0.606)
  })
})

const thresholds = {
  tight: 0.9,
  cpu: { warn: 0.8, fail: 0.9 },
  memory: { warn: 0.85, fail: 0.95 },
  disk: { warn: 0.85, fail: 0.9 },
} satisfies Schemas.NodeThresholds

test("a reservation is tight at the server's threshold and never severe", () => {
  const reserved = (share: number) =>
    fillHealth(thresholds, "cpu", { basis: "reserved", share, whole: 1, amount: share })
  expect([0.85, 0.9, 1].map(reserved)).toEqual(["ok", "warn", "warn"])
})

test("measured usage warns and becomes critical at the server's thresholds", () => {
  for (const [room, percent, expected] of [
    ["memory", 82, "ok"],
    ["memory", 85, "warn"],
    ["memory", 91, "warn"],
    ["memory", 95, "fail"],
    ["disk", 82, "ok"],
    ["disk", 85, "warn"],
    ["disk", 89, "warn"],
    ["disk", 90, "fail"],
  ] as const) {
    const node = {
      capacity: { memory: "100Mi" },
      usage: { memory: percent + "Mi" },
      disk: disk(100, 100 - percent),
    } as Partial<Schemas.NodeView> as Schemas.NodeView
    const fill = nodeFill(node, room)
    if (!fill) throw new Error("Expected a measurement")
    expect(fillHealth(thresholds, room, fill)).toBe(expected)
  }
})

test("only a complete pod scan gives the amount left to reserve", () => {
  const cpu = { whole: 2000, amount: 1825 }
  expect(unreserved(cpu, "complete")).toBe(175)
  expect(unreserved({ ...cpu, amount: 2100 }, "complete")).toBe(0)
  expect(unreserved(cpu, "partial")).toBeUndefined()
  expect(unreserved(cpu, "unreadable")).toBeUndefined()
})
