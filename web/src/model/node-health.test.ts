import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { groupIncidents } from "@/model/incidents"
import {
  gaugeFill,
  diskShare,
  fillHealth,
  memoryParts,
  memoryPressure,
  memoryReserved,
  memoryUsed,
} from "@/model/node-health"
import { databaseFill, missingReason, volumeFill } from "@/model/volume-use"

const GiB = 2 ** 30

const disk = (capacity: number, available: number) => ({
  capacityBytes: capacity * GiB,
  availableBytes: available * GiB,
  usedBytes: (capacity - available) * GiB,
})

const MEMORY = { warn: 0.85, fail: 0.95 }

describe("fill", () => {
  test("is ok below the warning, then warn, then fail", () => {
    expect(fillHealth(undefined, MEMORY)).toBe("ok")
    expect(fillHealth(0.84, MEMORY)).toBe("ok")
    expect(fillHealth(0.85, MEMORY)).toBe("warn")
    expect(fillHealth(0.95, MEMORY)).toBe("fail")
  })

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

describe("a volume's fill", () => {
  test("nothing measured, nothing to say", () => {
    expect(volumeFill([], "data", "db")).toBeUndefined()
  })

  test("one claim: taken of capacity, with the server's health", () => {
    const fill = volumeFill([volume("uploads", 10, 2.4)], "uploads", "web")
    expect(fill).toMatchObject({ replicas: 1, health: "ok" })
    expect(fill?.takenBytes).toBeCloseTo(7.6 * GiB)
    expect(volumeFill([volume("uploads", 10, 1.4, "warn")], "uploads", "web")?.health).toBe("warn")
  })

  test("a StatefulSet's replicas: the fullest claim counts, others' claims do not", () => {
    const items = [
      volume("data-db-0", 10, 8),
      volume("data-db-1", 10, 0.5, "fail"),
      volume("data-db-2", 10, 6),
      volume("data-dbx-0", 10, 0),
    ]
    const fill = volumeFill(items, "data", "db")
    expect(fill).toMatchObject({ claim: "data-db-1", replicas: 3, health: "fail" })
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
    const fill = volumeFill([volume("uploads", 10, 2.4)], "uploads", "web")
    const refused = { error: { code: 403, reason: "Forbidden", message: "no" } }
    expect(missingReason({ items: [] }, [fill])).toBeUndefined()
    expect(missingReason({ items: [] }, [fill, undefined])).toBe("not-collected")
    expect(missingReason(refused, [undefined])).toBe("refused")
  })
})

const incident = (
  name: string,
  more: Partial<Schemas.Incident> = {},
  services: string[] = [],
): Schemas.Incident => ({
  id: `incidents/node/${name}`,
  kind: "nodeNotReady",
  cause: { key: "incident.nodeNotReady.cause", params: { node: name, status: "Unknown" } },
  why: { key: "incident.nodeNotReady.why" },
  fix: { key: "incident.nodeNotReady.fix", params: { node: name } },
  fault: { layer: "cluster", fixer: "clusterAdmin" },
  domains: [],
  evidence: [],
  projects: [],
  services: services.map((s) => {
    const [project = "", service = ""] = s.split("/")
    return { id: `${project}/Deployment/${service}`, project, kind: "Deployment", name: service }
  }) as Schemas.AffectedService[],
  ...more,
})

describe("incidents", () => {
  test("none, no groups; one is its own group", () => {
    expect(groupIncidents([])).toEqual([])
    expect(groupIncidents([incident("a", {}, ["shop/web"])])).toMatchObject([
      { incidents: [{ id: "incidents/node/a" }], projects: 1 },
    ])
  })

  test("25 nodes not reporting are one group, with each service once", () => {
    const many = Array.from({ length: 25 }, (_, i) =>
      incident(`n-${i}`, {}, [`p-${i % 12}/web`, "shop/db"]),
    )
    const [group, ...rest] = groupIncidents(many)
    expect(rest).toEqual([])
    expect(group?.incidents).toHaveLength(25)
    expect(group?.services).toHaveLength(13)
    expect(group?.projects).toBe(13)
  })

  test("not ready and not reporting stay apart, and each component is its own", () => {
    const groups = groupIncidents([
      incident("a"),
      incident("b", {
        cause: { key: "incident.nodeNotReady.cause", params: { node: "b", status: "False" } },
      }),
      incident("c"),
      incident("x", { id: "incidents/component/cert-manager", kind: "componentDown" }),
      incident("y", { id: "incidents/component/cluster-dns", kind: "componentDown" }),
    ])
    expect(groups.map((g) => g.incidents.length)).toEqual([2, 1, 1, 1])
  })
})

describe("memory split", () => {
  const node = {
    memory: {
      systemBytes: GiB,
      componentsBytes: 2 * GiB,
      servicesBytes: 3 * GiB,
      freeBytes: 2 * GiB,
    },
    conditions: [{ type: "MemoryPressure", status: "True" }],
  } as Schemas.NodeView

  test("is system, components, services and free, in that order", () => {
    expect(memoryParts(node)).toEqual([GiB, 2 * GiB, 3 * GiB, 2 * GiB])
    expect(memoryParts({ ...node, memory: undefined })).toBeUndefined()
  })

  test("pressure is the kubelet's condition when it is True", () => {
    expect(memoryPressure(node)).toBe(true)
    expect(
      memoryPressure({ ...node, conditions: [{ type: "MemoryPressure", status: "False" }] }),
    ).toBe(false)
    expect(memoryPressure({ ...node, conditions: [] })).toBe(false)
  })
})

describe("a node with a system reserve (#1854)", () => {
  const MiB = 2 ** 20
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

  test("what pods reserve is over allocatable, with what is left to reserve", () => {
    const reserved = memoryReserved(node(3600, "False"))
    expect(reserved?.share).toBeCloseTo(0.6)
    expect(reserved?.headroom).toBe(2400 * MiB)
  })

  test("requests over allocatable leave negative room", () => {
    const reserved = memoryReserved(node(6600, "False"))
    expect(reserved?.share).toBeCloseTo(1.1)
    expect(reserved?.headroom).toBe(-600 * MiB)
  })

  test("the kubelet's pressure stands apart from both shares", () => {
    expect(memoryPressure(node(3600, "False"))).toBe(false)
    expect(memoryPressure(node(3600, "True"))).toBe(true)
    expect(memoryUsed(node(3600, "True"))).toBeCloseTo(0.606)
  })

  test("without pods listed there is nothing reserved to show", () => {
    expect(memoryReserved({ ...node(0, "False"), requests: undefined })).toBeUndefined()
  })
})

describe("a memory bar over capacity (#1854)", () => {
  const mi = 1024 * 1024
  const bar = (usage?: number, requests = 3000 * mi) =>
    gaugeFill({ whole: 10000 * mi, allocatable: 6000 * mi, requests, usage, tight: 0.9 })

  test("with use, the reserve opens the bar and the requests mark starts after it", () => {
    const { reserve, mark } = bar(5000 * mi)
    expect(reserve).toBeCloseTo(0.4)
    expect(mark).toBeCloseTo(0.7)
  })

  test("requests over allocatable stop the mark at the end", () => {
    expect(bar(5000 * mi, 6600 * mi).mark).toBe(1)
  })

  test("without use, the bar is over allocatable and draws no reserve", () => {
    const { lead, reserve, mark } = bar(undefined)
    expect(lead).toBeCloseTo(0.5)
    expect(reserve).toBeUndefined()
    expect(mark).toBeUndefined()
  })
})
