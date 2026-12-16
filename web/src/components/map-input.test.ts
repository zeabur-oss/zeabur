import { describe, expect, test } from "bun:test"

import { mapOf, textAfter } from "@/components/map-input"
import { stringify } from "yaml"

describe("a release's values as YAML", () => {
  test("goes to the API as the map it reads as, flow or block", () => {
    const auth = { type: "apiKey", apiKey: { name: "model", key: "anthropic" } }
    expect(mapOf("{type: apiKey, apiKey: {name: model, key: anthropic}}")).toEqual(auth)
    expect(mapOf("type: apiKey\napiKey:\n  name: model\n  key: anthropic\n")).toEqual(auth)
  })

  test("reads back the YAML a kept map is shown as", () => {
    const kept = {
      type: "apiKey",
      apiKey: {
        name: "model",
        key: "true",
        octal: "0o123",
        colon: "ends:",
        nested: { value: "a: b", exp: "1e3" },
      },
    }
    expect(mapOf(stringify(kept))).toEqual(kept)
  })

  test("goes as the text when it is no map, for the server to refuse", () => {
    expect(mapOf("apiKey")).toBe("apiKey")
    expect(mapOf("- a\n- b\n")).toBe("- a\n- b\n")
    expect(mapOf("type: [")).toBe("type: [")
  })

  test("is an empty map when empty", () => {
    expect(mapOf("  \n")).toEqual({})
  })
})

describe("a value changed outside the editor", () => {
  test("shows the new value, and leaves the editor's own value alone", () => {
    const typed = mapOf("rbac:\n  clusterWide: true\n")
    expect(textAfter(typed, typed)).toBeUndefined()
    const switched = { rbac: { clusterWide: false }, watchNamespaces: ["team-a"] }
    expect(mapOf(textAfter(switched, typed) ?? "")).toEqual(switched)
  })
})
