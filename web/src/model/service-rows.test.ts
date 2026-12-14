import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  compareRows,
  projectHealth,
  rowHealthy,
  rowKey,
  rowName,
  rowNeedsAttention,
  rowsOf,
} from "@/model/service-rows"
import { withoutDatabases } from "@/model/database-parts"
import { database, owner, ownerReference, pod, project, service } from "@/test/fixtures"

const failing = (name: string, fields: Partial<Schemas.Service> = {}) =>
  service({ name, status: { ...service().status, health: "fail" }, ...fields })

test("a failing database makes the project fail, as in the projects list", () => {
  const health = projectHealth(
    [service(), service({ name: "api" })],
    [database({ status: { health: "fail", word: "failed" } })],
  )
  expect(health).toEqual({
    services: 3,
    healthy: 2,
    progressing: 0,
    warning: 0,
    failing: 1,
    worst: "fail",
  })
})

test("a failing database's own workload is not counted a second time", () => {
  const psmdb = owner({
    kind: "PerconaServerMongoDB",
    metadata: { name: "mongo", uid: "m" },
    engine: "MongoDB",
  })
  const rs0 = failing("mongo-rs0", {
    kind: "StatefulSet",
    ownerReferences: [ownerReference({ uid: "m" })],
  })
  const shown = withoutDatabases(project({ owners: [psmdb], services: [service(), rs0] }))
  const health = projectHealth(shown.services, [
    database({ name: "mongo", status: { health: "fail", word: "failed" } }),
  ])
  expect([health.services, health.failing]).toEqual([2, 1])
})

test("a CronJob's run is not counted, as in the projects list", () => {
  const run = failing("nightly-1", {
    kind: "Job",
    ownerReferences: [ownerReference({ uid: "c" })],
  })
  expect(projectHealth([service(), run], []).worst).toBe("ok")
})

test("a paused or unknown database counts as healthy, like an idle service", () => {
  const health = projectHealth(
    [],
    [
      database({ name: "a", status: { health: "idle", word: "paused" } }),
      database({ name: "b", status: { health: "idle", word: "unknown" } }),
    ],
  )
  expect([health.services, health.healthy, health.worst]).toEqual([2, 2, "ok"])
})

test("a database starting keeps a fine project in progress", () => {
  expect(
    projectHealth([service()], [database({ status: { health: "progress", word: "rollingOut" } })])
      .worst,
  ).toBe("progress")
})

test("databases are rows next to the workloads, sorted by status with them", () => {
  const rows = rowsOf(
    [service({ name: "web" })],
    [database({ name: "orders", status: { health: "warn", word: "degraded" } })],
  ).toSorted((a, b) => compareRows("status", a, b))
  expect(rows.map(rowName)).toEqual(["orders", "web"])
  expect(rowNeedsAttention(rows[0])).toBe(true)
  expect(rowHealthy(rows[1])).toBe(true)
})

test("a database and a workload of one name are different rows", () => {
  const [web, db] = rowsOf([service({ name: "pg" })], [database({ name: "pg" })])
  expect(rowKey(web)).not.toBe(rowKey(db))
})

test("a database sorts by its own restarts and ready members", () => {
  const [web, db] = rowsOf(
    [service({ name: "web", pods: [pod({ restarts: 1 })] })],
    [database({ name: "pg", members: 2, ready: 1, pods: [pod({ restarts: 4 })] })],
  )
  expect(compareRows("restarts", web, db)).toBeLessThan(0)
  expect(compareRows("ready", db, web)).toBeLessThan(0)
})
