import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { diskWarning } from "@/routes/cluster/disks-head"

const full = (...shares: [string, number][]): Schemas.NodeIssueGroup => ({
  kind: "diskFull",
  health: "warn",
  problem: true,
  nodes: shares.map(([node, share]) => ({
    node,
    issues: [
      { kind: "reservedCpu", health: "warn", share: 0.99 },
      { kind: "diskFull", health: "warn", share },
    ],
  })),
  says: [],
})

test("a full disk is told of its server, with the share of its disk", () => {
  expect(diskWarning(full(["vps-1", 0.876]))).toMatchObject({
    server: "vps-1",
    cause: {
      key: "diagnosis.nodeDiskFull.cause",
      params: { node: "vps-1", nodes: "1", percent: "88", severity: "warn" },
    },
  })
})

test("several full servers are one warning, which names none to view", () => {
  const warning = diskWarning(full(["vps-1", 0.9], ["vps-2", 0.87]))
  expect(warning?.server).toBeUndefined()
  expect(warning?.cause.params?.nodes).toBe("2")
})

test("what is wrong with other parts of a server is no disk warning", () => {
  expect(diskWarning({ ...full(["vps-1", 0.9]), kind: "memoryFull" })).toBeUndefined()
})
