import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { cleanupOf, undoOf } from "@/model/undo"

type Change = Schemas.Change

const api = { kind: "Deployment", name: "api" } as const
/** A plan that scales api from `replicas`. */
const from = (replicas: number) => ({
  preview: {
    rollouts: [
      { workload: api, actions: ["scale" as const], downtime: false, fromReplicas: replicas },
    ],
  },
})

const policies = { group: "networking.k8s.io", version: "v1", resource: "networkpolicies" }
const remove: Change = { op: "delete", resource: policies, name: "zeabur-isolate-api" }

const isolate = {
  apiVersion: "networking.k8s.io/v1",
  kind: "NetworkPolicy",
  metadata: { name: "zeabur-isolate-api" },
  spec: { podSelector: { matchLabels: { app: "api" } }, policyTypes: ["Ingress"] },
}

describe("undoOf", () => {
  test("scaling is undone by scaling back to the replicas its plan scales from", () => {
    expect(undoOf([{ op: "scale", workload: api, replicas: 4 }], from(2))).toStrictEqual([
      { op: "scale", workload: api, replicas: 2 },
    ])
  })

  test("a creation is undone by deleting what was created, at the version it was created at", () => {
    const applied = [
      {
        target: {
          apiVersion: "networking.k8s.io/v1",
          kind: "NetworkPolicy",
          plural: "networkpolicies",
          name: "zeabur-isolate-api",
        },
        resourceVersion: "812",
      },
    ]
    expect(undoOf([{ op: "create", object: isolate }], {}, applied)).toStrictEqual([
      { ...remove, resourceVersion: "812" },
    ])
    // Without the version the creation returned there is nothing safe to delete.
    expect(undoOf([{ op: "create", object: isolate }], {})).toBe(undefined)
    expect(
      undoOf([{ op: "create", object: isolate }], {}, [
        { ...applied[0], resourceVersion: undefined },
      ]),
    ).toBe(undefined)
  })

  test("nothing else is, nor a scale whose plan does not say from how many", () => {
    expect(undoOf([remove], {})).toBe(undefined)
    expect(undoOf([{ op: "restart", workload: api }], {})).toBe(undefined)
    expect(undoOf([{ op: "scale", workload: api, replicas: 4 }], {})).toBe(undefined)
    expect(
      undoOf(
        [
          { op: "scale", workload: api, replicas: 4 },
          { op: "resources", workload: api },
        ],
        from(2),
      ),
    ).toBe(undefined)
  })
})

test("partial cleanup matches the reviewed API group and keeps the version returned by the write", () => {
  const object = {
    apiVersion: "pond.example/v1",
    kind: "Goose",
    name: "a",
    resourceVersion: "7",
    verb: "create",
  }
  const target = { ...object, plural: "geese" }
  const other = { ...target, apiVersion: "other.example/v1", plural: "gooses" }
  expect(cleanupOf([object], [other, target])).toEqual([
    {
      op: "delete",
      resource: { group: "pond.example", version: "v1", resource: "geese" },
      name: "a",
      resourceVersion: "7",
    },
  ])
  expect(cleanupOf([object], [other])).toEqual([])
  expect(cleanupOf([{ ...object, verb: "patch" }], [target])).toEqual([])
})
