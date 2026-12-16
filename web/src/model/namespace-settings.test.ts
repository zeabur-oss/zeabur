import { describe, expect, test } from "bun:test"

import { namesAt, namespaceSettings, withValue } from "@/model/namespace-settings"

const schema = {
  type: "object",
  properties: {
    watchNamespaces: {
      type: "array",
      items: { type: "string", format: "namespace", description: "A watched namespace." },
    },
    rbac: { type: "object", properties: { clusterWide: { type: "boolean" } } },
    operator: {
      type: "object",
      properties: { only: { type: "array", items: { type: "string", format: "namespace" } } },
    },
    tags: { type: "array", items: { type: "string" } },
  },
}

describe("namespace settings", () => {
  test("finds each list of namespaces through properties", () => {
    expect(namespaceSettings(schema)).toEqual([
      { path: ["watchNamespaces"], description: "A watched namespace." },
      { path: ["operator", "only"], description: undefined },
    ])
  })

  test("reads the person's list over the catalog's", () => {
    const catalog = { watchNamespaces: ["default"] }
    expect(namesAt({}, catalog, ["watchNamespaces"])).toEqual(["default"])
    expect(namesAt({ watchNamespaces: ["a"] }, catalog, ["watchNamespaces"])).toEqual(["a"])
  })

  test("writes a nested list and keeps the rest of the layer", () => {
    const layer = { operator: { replicas: 2 }, other: true }
    expect(withValue(layer, ["operator", "only"], ["a"])).toEqual({
      operator: { replicas: 2, only: ["a"] },
      other: true,
    })
  })
})
