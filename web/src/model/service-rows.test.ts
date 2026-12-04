import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  compareRows,
  healthWithDatabases,
  rowHealthy,
  rowKey,
  rowName,
  rowNeedsAttention,
  rowsOf,
} from "@/model/service-rows"
import { database, pod, service } from "@/test/fixtures"

const fine: Schemas.ProjectHealth = {
  services: 2,
  healthy: 2,
  progressing: 0,
  warning: 0,
  failing: 0,
  worst: "ok",
}

test("a failing database makes the project fail, as in the projects list", () => {
  const health = healthWithDatabases(fine, [database({ state: "failed" })])
  expect(health).toEqual({ ...fine, services: 3, failing: 1, worst: "fail" })
})

test("a paused or unknown database counts as healthy, like an idle service", () => {
  const health = healthWithDatabases(fine, [
    database({ name: "a", state: "paused" }),
    database({ name: "b", state: "unknown" }),
  ])
  expect(health).toEqual({ ...fine, services: 4, healthy: 4 })
})

test("a database starting keeps a fine project in progress", () => {
  expect(healthWithDatabases(fine, [database({ state: "progressing" })]).worst).toBe("progress")
})

test("databases are rows next to the workloads, sorted by status with them", () => {
  const rows = rowsOf(
    [service({ name: "web" })],
    [database({ name: "orders", state: "degraded" })],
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
