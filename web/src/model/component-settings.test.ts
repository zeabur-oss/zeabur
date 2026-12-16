import { describe, expect, test } from "bun:test"

import { settingFields, valueAt, withValue } from "@/model/component-settings"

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
    expect(withValue(layer, ["rbac", "clusterWide"], false)).toEqual({
      rbac: { create: true, clusterWide: false },
      other: true,
    })
  })
})
