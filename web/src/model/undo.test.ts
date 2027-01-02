import { test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { cleanupOf, undoing } from "@/model/undo"

type Change = Schemas.Change

const policies = { group: "networking.k8s.io", version: "v1", resource: "networkpolicies" }
const remove: Change = { op: "delete", resource: policies, name: "zeabur-isolate-api" }
const target = {
  apiVersion: "networking.k8s.io/v1",
  kind: "NetworkPolicy",
  plural: "networkpolicies",
  name: "zeabur-isolate-api",
}

test("an undo deletes the very object that the apply created, or is not offered", () => {
  const scale: Change = {
    op: "scale",
    workload: { kind: "Deployment", name: "api" },
    replicas: 2,
  }
  expect(undoing([scale, remove], [{ target, uid: "u-1" }])).toStrictEqual([
    scale,
    { ...remove, uid: "u-1" },
  ])
  expect(undoing([remove], [{ target }])).toBeUndefined()
  expect(undoing([remove], [])).toBeUndefined()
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
