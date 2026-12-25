import { describe, expect, test } from "bun:test"

import { entersList, settingInputs, valueIn, withValue } from "@/model/component-settings"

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
    replicas: { type: "integer", minimum: 1, title: "Copies" },
    kind: { enum: ["Deployment", "DaemonSet"] },
    pool: { type: "array", items: { type: "object" } },
    labels: { type: "object", additionalProperties: { type: "string" } },
  },
}

describe("component settings", () => {
  test("gives a field to each leaf a form can draw, in schema order, and leaves the rest", () => {
    const fields = settingInputs(schema)
    expect(fields.map(({ paths }) => paths)).toEqual([
      [["watchNamespaces"]],
      [["rbac", "clusterWide"]],
      [["replicas"]],
      [["kind"]],
    ])
    expect(fields.map(({ input }) => input.description)).toEqual([
      "A watched namespace.",
      "Every namespace.",
      "",
      "",
    ])
    expect(fields[2]?.input).toMatchObject({
      label: "Copies",
      schema: { type: "integer", minimum: 1 },
    })
    expect(fields[3]?.input.schema.enum).toEqual(["Deployment", "DaemonSet"])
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
