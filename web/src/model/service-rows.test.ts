import { expect, test } from "bun:test"

import {
  compareRows,
  rowHealthy,
  rowKey,
  rowName,
  rowNeedsAttention,
  rowsOf,
} from "@/model/service-rows"
import { database, pod, service } from "@/test/fixtures"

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
