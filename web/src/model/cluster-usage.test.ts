import { describe, expect, test } from "bun:test"

import { groups, lead, maximum, wholeOf, type NamespaceUsage } from "@/model/cluster-usage"

const MiB = 1024 * 1024

function namespace(name: string, over: Partial<NamespaceUsage> = {}): NamespaceUsage {
  return {
    origin: { apiVersion: "v1", kind: "Namespace", name: name },
    namespace: name,
    adopted: false,
    system: false,
    pods: 1,
    requests: { cpu: "100m", memory: "128Mi" },
    limits: { cpu: "0", memory: "0" },
    unlimited: { cpu: 1, memory: 1 },
    ...over,
  } as NamespaceUsage
}

describe("cluster usage", () => {
  test("a row leads with measured use, and with what it reserves before metrics answer", () => {
    const reservedOnly = namespace("shop")
    const measured = namespace("shop", {
      usage: { cpu: "40m", memory: "300Mi", pods: "1" },
    })
    expect(lead(reservedOnly, "memory")).toBe(128 * MiB)
    expect(lead(measured, "memory")).toBe(300 * MiB)
  })

  test("projects come first and Kubernetes' own namespaces apart, each largest first", () => {
    const { projects, others, system } = groups(
      [
        namespace("kube-system", { system: true }),
        namespace("small", { adopted: true }),
        namespace("lab"),
        namespace("big", {
          adopted: true,
          requests: { cpu: "100m", memory: "900Mi" },
        }),
      ],
      "memory",
    )
    expect(projects.map((p) => p.namespace)).toEqual(["big", "small"])
    expect(others.map((p) => p.namespace)).toEqual(["lab"])
    expect(system.map((p) => p.namespace)).toEqual(["kube-system"])
  })

  test("without the namespaces' labels nothing counts as a project", () => {
    const { projects, others } = groups([namespace("shop", { adopted: undefined })], "cpu")
    expect(projects).toEqual([])
    expect(others.map((p) => p.namespace)).toEqual(["shop"])
  })

  test("the maximum is known only when every pod sets a limit", () => {
    const limits = { cpu: "1", memory: "512Mi" }
    const someUnlimited = namespace("shop", { limits, unlimited: { cpu: 0, memory: 1 } })
    const allLimited = namespace("shop", { limits, unlimited: { cpu: 0, memory: 0 } })
    expect(maximum(someUnlimited, "memory")).toBeUndefined()
    expect(maximum(allLimited, "memory")).toBe(512 * MiB)
  })

  describe("the whole cluster", () => {
    const totals = {
      capacity: { cpu: "4", memory: "4000Mi" },
      allocatable: { cpu: "3", memory: "3000Mi" },
      requests: { cpu: "1", memory: "1000Mi" },
      usage: { cpu: "500m", memory: "2000Mi" },
    }
    const nodes = {
      items: [{ usage: totals.usage }, { usage: totals.usage }],
      podScan: "complete" as const,
      totals,
    }
    const used = { usage: { cpu: "100m", memory: "500Mi", pods: "1" } }
    const parts = groups(
      [
        namespace("shop", { adopted: true, ...used }),
        namespace("kube-system", { system: true, ...used }),
      ],
      "memory",
    )

    test("every part and what is free add up to it", () => {
      const { size, system, free } = wholeOf(parts, "memory", true, nodes)
      expect(size).toBe(4000 * MiB)
      expect(system).toBe(1500 * MiB)
      expect(free).toBe(2000 * MiB)
    })

    test("without measured use the shares are of what can be reserved", () => {
      expect(wholeOf(parts, "memory", false, nodes).size).toBe(3000 * MiB)
    })

    test("a pod that waits for a server takes nothing from what is not reserved", () => {
      const waiting = groups(
        [
          namespace("shop", {
            adopted: true,
            requests: { cpu: "100m", memory: "2500Mi" },
          }),
        ],
        "memory",
      )
      expect(wholeOf(waiting, "memory", false, nodes).free).toBe(2000 * MiB)
    })

    test("nodes that were not read leave the amounts without a share", () => {
      expect(wholeOf(parts, "memory", true)).toEqual({ system: 500 * MiB })
    })

    test("a server that was not measured leaves the room unknown", () => {
      const partly = { ...nodes, items: [{ usage: totals.usage }, {}] }
      expect(wholeOf(parts, "memory", true, partly).free).toBeUndefined()
      expect(wholeOf(parts, "memory", true, partly).size).toBe(4000 * MiB)
    })

    test("pods that were not all read leave what is not reserved unknown", () => {
      expect(wholeOf(parts, "memory", false, nodes).free).toBeDefined()
      const partly = { ...nodes, podScan: "partial" as const }
      expect(wholeOf(parts, "memory", false, partly).free).toBeUndefined()
    })
  })
})
