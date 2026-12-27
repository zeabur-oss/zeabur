import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  rulesUnread,
  scalingFor,
  hoursOf,
  mostDuring,
  scalingChanges,
  scalingOf,
  scalingRule,
  scalingValid,
  triggerOf,
  type Hours,
  type Scaling,
} from "@/model/scaling"

const workload: Schemas.WorkloadRef = { kind: "Deployment", name: "web" }
const nine: Hours = {
  days: "weekdays",
  from: 9 * 60,
  to: 18 * 60 + 30,
  zone: "Asia/Taipei",
  replicas: "4",
}
const queue: Schemas.ScaleTrigger = {
  type: "rabbitmq",
  metadata: { queueName: "orders" },
  authenticationRef: { name: "rabbitmq" },
}
const rule = (more: Partial<Schemas.ScalingRule> = {}): Schemas.ScalingRule => ({
  workload,
  name: "web",
  minimum: 1,
  maximum: 8,
  triggers: [triggerOf(nine), queue],
  queue: true,
  state: "active",
  ...more,
})
const specOf = (change?: Schemas.Change) =>
  change?.op === "edit" ? JSON.parse(change.yaml).spec : undefined

test("missing KEDA and unreadable rules are different", () => {
  const data: Schemas.ProjectScaling = {
    id: "shop",
    canCreate: { allowed: false },
    items: [],
    horizontal: [workload],
    errors: [],
  }
  const read = { state: "known" as const, stale: false, data }
  const missing = { code: 404, reason: "NotFound", message: "" }
  expect(rulesUnread({ ...read, data: { ...data, error: missing } })).toBe(false)
  expect(rulesUnread({ ...read, data: { ...data, error: { ...missing, code: 403 } } })).toBe(true)
  expect(rulesUnread({ ...read, data: { ...data, errors: [missing] } })).toBe(true)
  expect(rulesUnread({ state: "failed", error: new Error() })).toBe(true)
  expect(scalingFor(data, workload).horizontal).toBe(true)
  expect(scalingFor(data, { ...workload, kind: "StatefulSet" }).horizontal).toBe(false)
})

describe("hours", () => {
  test("are cron times in their zone", () => {
    expect(triggerOf(nine).metadata).toEqual({
      timezone: "Asia/Taipei",
      start: "0 9 * * 1-5",
      end: "30 18 * * 1-5",
      desiredReplicas: "4",
    })
  })

  test("past midnight end on the days after", () => {
    const night = { ...nine, from: 22 * 60, to: 6 * 60 }
    expect(triggerOf(night).metadata.end).toBe("0 6 * * 2-6")
    expect(triggerOf({ ...night, days: "weekend" }).metadata.end).toBe("0 6 * * 0,1")
    expect(hoursOf(triggerOf(night))).toEqual(night)
  })

  test("are read back only from what the form writes", () => {
    const trigger = triggerOf(nine)
    expect(hoursOf(trigger)).toEqual(nine)
    const monthly = { ...trigger.metadata, start: "0 9 1 * *" }
    expect(hoursOf({ ...trigger, metadata: monthly })).toBeUndefined()
    expect(hoursOf({ ...trigger, name: "office" })).toBeUndefined()
    expect(hoursOf(queue)).toBeUndefined()
  })
})

describe("changes", () => {
  test("the first hours create the rule", () => {
    const after = { ...scalingOf(undefined, 2), hours: [nine] }
    const [change] = scalingChanges(workload, undefined, 2, after, ["web"])
    expect(change).toMatchObject({
      op: "create",
      object: {
        metadata: { name: "web-deployment", labels: { "zeabur.com/service": "web" } },
        spec: { minReplicaCount: 2, maxReplicaCount: 4, triggers: [{ type: "cron" }] },
      },
    })
  })

  test("an edit keeps the other triggers whole", () => {
    const before = rule({ idle: 0 })
    const after = { ...scalingOf(before, 4), hours: [], maximum: "10" }
    const [change] = scalingChanges(workload, before, 4, after, [])
    expect(specOf(change)).toEqual({ maxReplicaCount: 10, triggers: [queue] })
  })

  test("one setting changes only its own field of the rule", () => {
    const before = rule({ idle: 0, minimum: 2 })
    const now = scalingOf(before, 2)
    const later = { ...nine, to: nine.to + 60 }
    const saved = (edit: Partial<Scaling>) =>
      specOf(scalingChanges(workload, before, 2, { ...now, ...edit }, [])[0])
    expect(saved({ maximum: "10" })).toEqual({ maxReplicaCount: 10 })
    expect(saved({ otherwise: "3" })).toEqual({ minReplicaCount: 3, idleReplicaCount: null })
    expect(saved({ hours: [later] })).toEqual({ triggers: [triggerOf(later), queue] })
  })

  test("a maximum that was set above what the hours ask for stays", () => {
    const before = rule({ maximum: 20, triggers: [triggerOf(nine)] })
    const now = scalingOf(before, 1)
    const saved = (edit: Partial<Scaling>) =>
      specOf(scalingChanges(workload, before, 1, { ...now, ...edit }, [])[0])
    expect(saved({ otherwise: "2" })).toEqual({ minReplicaCount: 2, idleReplicaCount: null })
    expect(saved({ hours: [{ ...nine, replicas: "30" }] })).toMatchObject({ maxReplicaCount: 30 })
  })

  test("a maximum below what the hours ask for stays until they ask for another number", () => {
    const before = rule({ maximum: 3, triggers: [triggerOf({ ...nine, replicas: "10" })] })
    const now = scalingOf(before, 1)
    const saved = (edit: Partial<Scaling>) =>
      specOf(scalingChanges(workload, before, 1, { ...now, ...edit }, [])[0])
    expect(saved({})).toBeUndefined()
    const later = { ...nine, replicas: "10", from: 10 * 60 }
    expect(saved({ hours: [later] })).not.toHaveProperty("maxReplicaCount")
    expect(saved({ hours: [{ ...later, replicas: "12" }] })).toMatchObject({ maxReplicaCount: 12 })
  })

  test("the maximum stays at or above the kept minimum of a rule with an idle count", () => {
    const before = rule({ idle: 0, minimum: 5, maximum: 5, triggers: [triggerOf(nine)] })
    const later = { ...scalingOf(before, 0), hours: [{ ...nine, to: nine.to + 60 }] }
    expect(specOf(scalingChanges(workload, before, 0, later, [])[0])).not.toHaveProperty(
      "maxReplicaCount",
    )
    const fixed = { ...later, otherwise: "1" }
    expect(specOf(scalingChanges(workload, before, 0, fixed, [])[0])).toMatchObject({
      minReplicaCount: 1,
      maxReplicaCount: 4,
    })
  })

  test("without a trigger the rule goes and the service gets its fixed count", () => {
    const before = rule({ triggers: [triggerOf(nine)] })
    const after = { ...scalingOf(before, 4), hours: [] }
    expect(scalingChanges(workload, before, 4, after, [])).toEqual([
      {
        op: "delete",
        name: "web",
        resource: { group: "keda.sh", version: "v1alpha1", resource: "scaledobjects" },
      },
      { op: "scale", workload, replicas: 1 },
    ])
  })

  test("nothing changed is no change", () => {
    expect(scalingChanges(workload, rule(), 4, scalingOf(rule(), 4), [])).toEqual([])
  })
})

describe("the replicas during hours", () => {
  const during = (...hours: Partial<Hours>[]) =>
    mostDuring({ otherwise: "2", hours: hours.map((h) => ({ ...nine, ...h })) }, 0)

  test("are the most that hours at the same time ask for", () => {
    expect(during({}, { from: 17 * 60, to: 20 * 60, replicas: "6" })).toBe(6)
    expect(during({}, { from: nine.to, to: 20 * 60, replicas: "6" })).toBe(4)
    expect(during({}, { days: "weekend", replicas: "6" })).toBe(4)
    expect(during({}, { zone: "UTC", replicas: "6" })).toBe(4)
  })

  test("count the part after midnight, also from Saturday into Sunday", () => {
    const night = { from: 22 * 60, to: 6 * 60, replicas: "6" }
    expect(during({ from: 5 * 60, to: 7 * 60 }, night)).toBe(6)
    expect(during({ days: "daily", from: 60, to: 120 }, { ...night, days: "weekend" })).toBe(6)
  })

  test("are never fewer than at other times", () => {
    expect(during({ replicas: "1" })).toBe(2)
  })
})

test("the most replicas cover what the hours ask for", () => {
  const scaling = scalingOf(rule(), 4)
  expect(scalingValid(scaling)).toBe(true)
  expect(scalingValid({ ...scaling, maximum: "3" })).toBe(false)
  expect(scalingValid({ ...scaling, hours: [{ ...nine, zone: "Mars/Base" }] })).toBe(false)
  expect(scalingValid({ ...scaling, hours: [{ ...nine, to: nine.from }] })).toBe(false)
})

test("manual replicas require a readable list unless KEDA is absent", () => {
  const refused = { code: 403, reason: "Forbidden", message: "no list" }
  const malformed = { code: 422, reason: "Invalid", message: "bad trigger" }
  const empty: Schemas.ProjectScaling = {
    id: "shop",
    items: [],
    horizontal: [],
    errors: [],
    canCreate: { allowed: true },
  }
  const of = (more: Partial<Schemas.ProjectScaling>, stale = false) =>
    scalingRule({ state: "known", stale, data: { ...empty, ...more } }, workload)
  expect(of({ error: refused }).unread).toBe(true)
  expect(of({ errors: [malformed] }).unread).toBe(true)
  expect(of({}, true).unread).toBe(true)
  expect(of({ error: { ...refused, code: 404 } }).unread).toBe(false)
  expect(of({ horizontal: [workload], errors: [malformed] })).toMatchObject({
    horizontal: true,
    unread: false,
  })
  expect(of({ items: [rule()], errors: [malformed] })).toMatchObject({
    rule: rule(),
    unread: false,
  })
})
