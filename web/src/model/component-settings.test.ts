import { describe, expect, test } from "bun:test"

import {
  ownValue,
  settingFields,
  valueAt,
  valueWithoutOwn,
  withValue,
} from "@/model/component-settings"

const schema = {
  type: "object",
  properties: {
    watchNamespaces: {
      type: "array",
      items: { type: "string", format: "namespace", description: "A watched namespace." },
    },
    rbac: {
      type: "object",
      properties: { clusterWide: { type: "boolean", description: "Every namespace." } },
    },
    tags: { type: "array", items: { type: "string" } },
    replicas: { type: "integer" },
  },
}

describe("component settings", () => {
  test("finds the namespace lists and booleans through properties, in schema order", () => {
    expect(settingFields(schema)).toEqual([
      { path: ["watchNamespaces"], kind: "namespaces", description: "A watched namespace." },
      { path: ["rbac", "clusterWide"], kind: "boolean", description: "Every namespace." },
    ])
  })

  test("reads the person's value over the catalog's", () => {
    const catalog = { rbac: { clusterWide: true } }
    expect(valueAt({}, catalog, ["rbac", "clusterWide"])).toBe(true)
    expect(valueAt({ rbac: { clusterWide: false } }, catalog, ["rbac", "clusterWide"])).toBe(false)
  })

  test("writes a nested value and keeps the rest of the layer", () => {
    const layer = { rbac: { create: true }, other: true }
    expect(withValue(layer, {}, ["rbac", "clusterWide"], false)).toEqual({
      rbac: { create: true, clusterWide: false },
      other: true,
    })
  })

  test("takes a value out, and the maps it leaves empty", () => {
    const layer = { persistence: { defaultClass: true }, other: { a: 1, b: 2 } }
    expect(withValue(layer, {}, ["persistence", "defaultClass"], undefined)).toEqual({
      other: { a: 1, b: 2 },
    })
    expect(withValue(layer, {}, ["other", "a"], undefined)).toEqual({
      persistence: { defaultClass: true },
      other: { b: 2 },
    })
  })

  test("writes into a list of the catalog's as the whole list, and reads it back", () => {
    const catalog = {
      stores: [
        { name: "a", size: 1 },
        { name: "b", size: 2 },
      ],
    }
    const path = ["stores", "1", "size"]
    const layer = withValue({}, catalog, path, 5)
    expect(layer).toEqual({
      stores: [
        { name: "a", size: 1 },
        { name: "b", size: 5 },
      ],
    })
    expect(valueAt(layer, catalog, path)).toBe(5)
    expect(withValue({}, catalog, path, undefined)).toEqual({})
  })

  test("puts the catalog's value back in a list, and takes out a list that has no other edit", () => {
    const catalog = { stores: [{ size: 1 }, { size: 2 }] }
    const path = ["stores", "1", "size"]
    expect(withValue({ stores: [{ size: 1 }, { size: 5 }] }, catalog, path, undefined)).toEqual({})
    expect(withValue({ stores: [{ size: 9 }, { size: 5 }] }, catalog, path, undefined)).toEqual({
      stores: [{ size: 9 }, { size: 2 }],
    })
  })

  test("a list of the person's hides each item of the catalog's", () => {
    const catalog = { stores: [{ size: 1 }] }
    expect(valueAt({ stores: [] }, catalog, ["stores", "0", "size"])).toBeUndefined()
    expect(ownValue({}, ["stores", "0", "size"])).toBeUndefined()
  })

  test("sets a value in a list of the layer that is shorter than the catalog's", () => {
    const catalog = { stores: [{ size: 1 }, { size: 2, zone: "a" }] }
    const path = ["stores", "1", "size"]
    expect(withValue({ stores: [] }, catalog, path, 5)).toEqual({
      stores: [{ size: 1 }, { size: 5, zone: "a" }],
    })
    expect(withValue({ stores: [{ size: 9 }] }, catalog, path, 5)).toEqual({
      stores: [{ size: 9 }, { size: 5, zone: "a" }],
    })
  })

  test("without the person's own value the catalog's holds, except in a list of theirs", () => {
    const catalog = { stores: [{ size: 2 }], replicas: 1 }
    expect(valueWithoutOwn({ replicas: 3 }, catalog, ["replicas"])).toBe(1)
    expect(valueWithoutOwn({ stores: [{ size: 5 }] }, catalog, ["stores", "0", "size"])).toBe(2)
    expect(valueWithoutOwn({ stores: [{}] }, catalog, ["stores", "0", "size"])).toBeUndefined()
  })
})
