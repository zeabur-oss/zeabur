import { describe, expect, test } from "bun:test"

import { pick, settingFields, valueAt, withValue } from "@/model/component-settings"

const seaweed = {
  type: "object",
  properties: {
    watchNamespaces: {
      type: "array",
      items: { type: "string", format: "namespace", description: "A namespace it manages." },
    },
    rbac: {
      type: "object",
      properties: { clusterWide: { type: "boolean", description: "Every namespace." } },
    },
    image: { type: "string", description: "The image." },
    tags: { type: "array", items: { type: "string" } },
  },
}

describe("settingFields", () => {
  test("draws namespace lists and booleans, not other values", () => {
    const fields = settingFields(seaweed)
    expect(fields).toContainEqual({
      path: ["watchNamespaces"],
      kind: "namespaces",
      description: "A namespace it manages.",
    })
    expect(fields).toContainEqual({
      path: ["rbac", "clusterWide"],
      kind: "boolean",
      description: "Every namespace.",
    })
    expect(fields.map((f) => f.path.join("."))).not.toContain("image")
    expect(fields.map((f) => f.path.join("."))).not.toContain("tags")
  })
})

describe("values", () => {
  test("the person's layer wins over the catalog's", () => {
    const catalog = { rbac: { clusterWide: true } }
    expect(valueAt({}, catalog, ["rbac", "clusterWide"])).toBe(true)
    expect(valueAt({ rbac: { clusterWide: false } }, catalog, ["rbac", "clusterWide"])).toBe(false)
  })

  test("a value goes into nested maps and keeps their other keys", () => {
    const layer = withValue({ rbac: { other: 1 } }, ["rbac", "clusterWide"], false)
    expect(layer).toEqual({ rbac: { other: 1, clusterWide: false } })
  })
})

describe("pick", () => {
  test("the first namespace checked brings those in use", () => {
    expect(pick([], ["files"], "team-a", true)).toEqual(["files", "team-a"])
  })

  test("later checks and unchecks change one name", () => {
    expect(pick(["files"], ["files"], "team-a", true)).toEqual(["files", "team-a"])
    expect(pick(["files", "team-a"], ["files"], "files", false)).toEqual(["team-a"])
  })
})
