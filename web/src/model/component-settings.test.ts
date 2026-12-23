import { describe, expect, test } from "bun:test"

import { entersList, settingFields, valueIn, withValue } from "@/model/component-settings"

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

  test("reads a value, and nothing where a map is missing", () => {
    expect(valueIn({ rbac: { clusterWide: false } }, ["rbac", "clusterWide"])).toBe(false)
    expect(valueIn({}, ["rbac", "clusterWide"])).toBeUndefined()
  })

  test("writes a nested value and keeps the rest of the layer", () => {
    const layer = { rbac: { create: true }, other: true }
    expect(withValue(layer, ["rbac", "clusterWide"], false)).toEqual({
      rbac: { create: true, clusterWide: false },
      other: true,
    })
  })

  test("takes a value out, and the maps it leaves empty", () => {
    const layer = { persistence: { defaultClass: true }, other: { a: 1, b: 2 } }
    expect(withValue(layer, ["persistence", "defaultClass"], undefined)).toEqual({
      other: { a: 1, b: 2 },
    })
    expect(withValue(layer, ["other", "a"], undefined)).toEqual({
      persistence: { defaultClass: true },
      other: { b: 2 },
    })
  })

  test("knows a path that goes into a list, and not one to a list", () => {
    const catalog = { stores: [{ size: 1 }], watchNamespaces: ["a"] }
    expect(entersList(catalog, ["stores", "0", "size"])).toBe(true)
    expect(entersList(catalog, ["watchNamespaces"])).toBe(false)
  })
})
