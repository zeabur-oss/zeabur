import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { eventRows, eventWord, serviceEventRows } from "@/model/events"
import { origin } from "@/test/fixtures"

type ClusterEvent = Schemas.ClusterEventView

const event = (id: string, more: Partial<ClusterEvent>): ClusterEvent => ({
  id,
  origin: origin("Event", id),
  type: "Warning",
  reason: "BackOff",
  note: "",
  count: 1,
  ...more,
})
const service = { kind: "Deployment", name: "web", namespace: "blog" }
const pod = (name: string) => ({ kind: "Pod", name, namespace: "blog" })
const container = (name: string, inside: string) => ({
  ...pod(name),
  fieldPath: `spec.containers{${inside}}`,
})

describe("an event in plain words", () => {
  test("an image that cannot be pulled is said as that, whatever the reason", () => {
    expect(eventWord({ reason: "BackOff", warning: "imagePull" })).toBe("imagePull")
    expect(eventWord({ reason: "BackOff", warning: "crashLoop" })).toBe("restarting")
  })

  test("a scheduled job makes runs, a service makes replicas", () => {
    expect(
      eventWord({ reason: "SuccessfulCreate", regarding: { kind: "CronJob", name: "report" } }),
    ).toBe("runStarted")
    expect(
      eventWord({ reason: "SuccessfulCreate", regarding: { kind: "ReplicaSet", name: "web-1" } }),
    ).toBe("replicaCreated")
  })

  test("a reason without words has none", () => {
    expect(eventWord({ reason: "SomethingNew" })).toBeUndefined()
    expect(eventWord({ reason: "toString" })).toBeUndefined()
  })
})

describe("the rows of the cluster's events", () => {
  test("an image that cannot be pulled is one row, with the message that says why", () => {
    const why = 'Failed to pull image "ghcr.io/example/blog:2": not found'
    const image = { service, warning: "imagePull", regarding: container("web-2", "web") } as const
    const older = 'Failed to pull image "ghcr.io/example/blog:1-with-a-long-tag": not found'
    const rows = eventRows([
      event("a", { ...image, type: "Normal", note: "Back-off pulling image", count: 5 }),
      event("b", { ...image, reason: "Failed", note: "Error: ErrImagePull", count: 2 }),
      event("c", { ...image, reason: "Failed", note: why, count: 2 }),
      event("d", { ...image, regarding: container("web-1", "web"), note: older }),
    ])
    expect(rows).toHaveLength(1)
    expect(rows[0]).toMatchObject({ count: 10, warning: true, event: { id: "a", note: why } })
  })

  test("two containers of one service keep a row each", () => {
    const failed = { service, reason: "Failed", warning: "imagePull" } as const
    const rows = eventRows([
      event("a", { ...failed, regarding: container("web-1", "web"), note: "not found" }),
      event("b", { ...failed, regarding: container("web-1", "proxy"), note: "unauthorized" }),
    ])
    expect(rows.map((row) => row.event.note)).toEqual(["not found", "unauthorized"])
  })

  test("other causes, other services and other objects keep their own rows", () => {
    const rows = eventRows([
      event("a", { service, count: 3 }),
      event("b", { service, count: 4, regarding: pod("web-2") }),
      event("c", { service, reason: "Unhealthy" }),
      event("d", { service: { ...service, namespace: "shop" } }),
      event("e", { regarding: pod("gone") }),
      event("f", { service, reason: "Failed", note: 'Error: secret "db" not found' }),
      event("g", { service, reason: "Failed", note: 'Error: configmap "app" not found' }),
      event("h", {}),
    ])
    expect(rows.map((row) => [row.event.id, row.count])).toEqual([
      ["a", 7],
      ["c", 1],
      ["d", 1],
      ["e", 1],
      ["f", 1],
      ["g", 1],
      ["h", 1],
    ])
  })
})

describe("the rows of one service's events", () => {
  test("a cause is one row for all replicas, with the newest event and every replica", () => {
    const at = (minute: number) => ({ lastSeenAt: `2026-10-02T00:0${minute}:00Z` })
    const rows = serviceEventRows([
      event("old", { ...at(1), regarding: container("web-1", "web"), count: 3 }),
      event("new", { ...at(4), regarding: container("web-2", "web"), count: 2 }),
      event("again", { ...at(2), regarding: container("web-1", "web") }),
      event("placed", { ...at(3), reason: "Scheduled", type: "Normal", regarding: pod("web-2") }),
    ])
    expect(rows.map(({ event: { id }, count, pods }) => [id, count, pods])).toEqual([
      ["new", 6, ["web-2", "web-1"]],
      ["placed", 1, ["web-2"]],
    ])
  })
})
