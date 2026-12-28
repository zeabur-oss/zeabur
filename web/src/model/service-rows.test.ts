import { expect, test } from "bun:test"

import {
  foldedLength,
  rowHealthy,
  rowKey,
  rowName,
  rowServers,
  rowUnhealthy,
  rowsOf,
  rowType,
  rowUsage,
  sortRows,
} from "@/model/service-rows"
import { database, origin, pod, project, projectUsage, service } from "@/test/fixtures"

const network = project()

test("databases are rows next to the workloads, sorted by status with them", () => {
  const rows = sortRows(
    rowsOf(
      [service({ name: "web" })],
      [database({ name: "orders", status: { health: "warn", word: "degraded" } })],
    ),
    "status",
    false,
    { network },
  )
  expect(rows.map(rowName)).toEqual(["orders", "web"])
  expect(rowUnhealthy(rows[0])).toBe(true)
  expect(rowHealthy(rows[1])).toBe(true)
})

test("a database and a workload of one name are different rows", () => {
  const [web, db] = rowsOf([service({ name: "pg" })], [database({ name: "pg" })])
  expect(rowKey(web)).not.toBe(rowKey(db))
})

test("a service has the first type that fits it", () => {
  const exposed = project({
    endpoints: [
      {
        name: "game",
        origin: { kind: "Service", name: "game" },
        provenance: {},
        type: "LoadBalancer",
        ports: [
          {
            port: 25565,
            protocol: "TCP",
            transport: "TCP",
            nodePort: 30565,
            origin: origin("Service", "game"),
          },
        ],
      },
    ],
  })
  const [store, job, site, game, worker] = rowsOf(
    [
      service({ name: "cache", dataStore: "redis", routeNames: ["cache"] }),
      service({ name: "report", kind: "CronJob", routeNames: ["report"] }),
      service({ name: "site", routeNames: ["site"] }),
      service({ name: "game", endpointNames: ["game"] }),
      service({ name: "worker" }),
    ],
    [],
  )
  expect(rowType(exposed, store)).toBe("data")
  expect(rowType(exposed, job)).toBe("jobs")
  expect(rowType(exposed, site)).toBe("domain")
  expect(rowType(exposed, game)).toBe("domain")
  expect(rowType(exposed, worker)).toBe("internal")
  const [db] = rowsOf([], [database({ name: "orders" })])
  expect(rowType(exposed, db)).toBe("data")
})

const sample = (name: string, memory: number) => ({
  pod: name,
  containers: [],
  origin: origin("Pod", name),
  cpuMillicores: 10,
  memoryBytes: memory,
})

test("usage is of all the running pods, and is unknown rather than zero without them", () => {
  const usage = projectUsage({ pods: { items: [sample("a", 100), sample("b", 50)] } })
  const of = (...names: string[]) =>
    rowUsage(rowsOf([service({ pods: names.map((name) => pod({ name })) })], [])[0], usage)?.memory
  expect(of("a", "b")).toBe(150)
  expect(of("a", "unsampled")).toBe(undefined)
  expect(of()).toBe(undefined)
})

test("numbers start from the largest, and unmeasured rows are last in both orders", () => {
  const usage = projectUsage({ pods: { items: [sample("small", 1), sample("large", 9)] } })
  const rows = rowsOf(
    ["none", "small", "large"].map((name) =>
      service({ name, pods: name === "none" ? [] : [pod({ name })] }),
    ),
    [],
  )
  const names = (reversed: boolean) =>
    sortRows(rows, "memory", reversed, { network, usage }).map(rowName)
  expect(names(false)).toEqual(["large", "small", "none"])
  expect(names(true)).toEqual(["small", "large", "none"])
})

test("a database sorts by its own restarts", () => {
  const rows = rowsOf(
    [service({ name: "web", pods: [pod({ restarts: 1 })] })],
    [database({ name: "pg", pods: [pod({ restarts: 4 })] })],
  )
  expect(sortRows(rows, "restarts", false, { network }).map(rowName)).toEqual(["pg", "web"])
})

test("the fold keeps every unhealthy row in the list", () => {
  const healthy = Array.from({ length: 30 }, (_, i) => service({ name: `s${i}` }))
  const broken = service({ name: "broken", status: { health: "fail", word: "failed" } })
  expect(foldedLength(rowsOf(healthy, []))).toBe(20)
  const rows = rowsOf([...healthy.slice(0, 25), broken, ...healthy.slice(25)], [])
  expect(rows.slice(0, foldedLength(rows)).map(rowName)).toContain("broken")
})

test("a row is on the servers of its running replicas", () => {
  const on = (node: string, phase = "Running") => pod({ name: node + phase, node, phase })
  const rows = rowsOf(
    [
      service({ name: "web", pods: [on("b"), on("a"), on("b"), on("c", "Succeeded")] }),
      service({ name: "off", pods: [] }),
    ],
    [database({ name: "pg", pods: [on("c")] })],
  )
  expect(rows.map(rowServers)).toEqual([["a", "b"], [], ["c"]])
  expect(sortRows(rows, "server", false, { network }).map(rowName)).toEqual(["web", "pg", "off"])
})
