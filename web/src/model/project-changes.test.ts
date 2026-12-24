import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { daysOf, isChange, versionsOf } from "@/model/project-changes"

const entry = (at: string, over: Partial<Schemas.TimelineEntry> = {}): Schemas.TimelineEntry => ({
  at,
  kind: "write",
  workload: { kind: "Deployment", name: "web" },
  message: { key: "timeline.write.helm" },
  ...over,
})

test("days are those of the chosen time zone", () => {
  const now = Date.parse("2026-10-26T01:00:00Z")
  const entries = ["2026-10-26T00:30:00Z", "2026-10-25T17:00:00Z", "2026-10-25T10:00:00Z"].map(
    (at) => entry(at),
  )
  const agoIn = (zone: string) =>
    daysOf(entries, now, zone).map(({ ago, items }) => [ago, items.length])
  expect(agoIn("UTC")).toEqual([
    [0, 1],
    [1, 2],
  ])
  expect(agoIn("Asia/Taipei")).toEqual([
    [0, 2],
    [1, 1],
  ])
})

test("warnings and the cluster's controllers are no changes", () => {
  const at = "2026-10-26T00:30:00Z"
  const by = (tool: Schemas.ManagerTool) => entry(at, { writer: { manager: tool, tool } })
  expect([by("kubectl"), by("autoscaler"), entry(at)].every(isChange)).toBe(true)
  expect([by("controller"), entry(at, { kind: "warning" })].some(isChange)).toBe(false)
})

test("an image change names the versions, or the images when the image is another one", () => {
  const change = (before: string, after: string) => versionsOf({ before, after })
  expect(change("r.io:5000/shop/web:1.8.1", "r.io:5000/shop/web:1.8.2")).toEqual(["1.8.1", "1.8.2"])
  expect(change("shop/web:1", "shop/site:1")).toEqual(["shop/web:1", "shop/site:1"])
  expect(change("r.io:5000/web", "r.io:5000/web:2")).toEqual(["r.io:5000/web", "r.io:5000/web:2"])
})
