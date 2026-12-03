import { describe, expect, test } from "bun:test"

import { mapOf } from "@/components/map-input"
import { toYaml } from "@/lib/yaml-out"

describe("a map input's YAML", () => {
  test("goes to the API as the map it reads as, flow or block", () => {
    const auth = { type: "apiKey", apiKey: { name: "model", key: "anthropic" } }
    expect(mapOf("{type: apiKey, apiKey: {name: model, key: anthropic}}")).toEqual(auth)
    expect(mapOf("type: apiKey\napiKey:\n  name: model\n  key: anthropic\n")).toEqual(auth)
  })

  test("reads back the YAML a kept map is shown as", () => {
    const kept = { type: "apiKey", apiKey: { name: "model", key: "true" } }
    expect(mapOf(toYaml([kept]))).toEqual(kept)
  })

  test("goes as the text when it is no map, for the server to refuse", () => {
    expect(mapOf("apiKey")).toBe("apiKey")
    expect(mapOf("- a\n- b\n")).toBe("- a\n- b\n")
    expect(mapOf("type: [")).toBe("type: [")
  })

  test("is no value when empty", () => {
    expect(mapOf("  \n")).toBe("")
  })
})
