import { describe, expect, test } from "bun:test"

import { readDocument, readYaml, writeYaml } from "@/lib/yaml"
import { toYaml } from "@/lib/yaml-out"

import shared from "../../../fixtures/yaml.json" with { type: "json" }

// `crates/zeabur-plan/src/create.rs` reads and writes the same cases.
describe("YAML means the same as in the API", () => {
  test.each(shared.read.map((c) => [c.yaml, c.value] as const))("reads %j", (yaml, value) => {
    expect(readYaml(yaml)).toEqual(value)
  })

  test.each(shared.unreadable)("does not read %j", (yaml) => {
    expect(() => readYaml(yaml)).toThrow()
  })

  test("a form writes text that both read back", () => {
    const { object, panel } = shared.written
    expect(toYaml([object])).toBe(panel)
    expect(readYaml(panel)).toEqual(object)
  })

  test("the API's text and an edited document read back", () => {
    const { object, api } = shared.written
    expect(readYaml(api)).toEqual(object)
    expect(readYaml(writeYaml(object))).toEqual(object)
    const document = readDocument(api)
    for (const [key, value] of Object.entries(object.data)) document.setIn(["data", key], value)
    expect(readYaml(String(document))).toEqual(object)
  })
})
