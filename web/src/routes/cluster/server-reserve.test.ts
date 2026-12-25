import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { canApply } from "@/routes/cluster/server-reserve"

const write = {} as Schemas.ClusterWrite
const db = {
  workload: { namespace: "shop", kind: "StatefulSet", name: "db" },
  stops: true,
}

test("a reservation that leaves a service nowhere to start is applied only when confirmed", () => {
  expect(canApply({ writes: [write], stuck: [db] }, false)).toBe(false)
  expect(canApply({ writes: [write], stuck: [db] }, true)).toBe(true)
  expect(canApply({ writes: [write], stuck: [] }, false)).toBe(true)
  expect(canApply({ writes: [], stuck: [] }, true)).toBe(false)
})
