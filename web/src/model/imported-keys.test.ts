import { describe, expect, test } from "bun:test"

import { importedKeys } from "@/model/imported-keys"

describe("importedKeys", () => {
  test("a config file gives each key with its value and the prefix", () => {
    expect(
      importedKeys({ keys: ["LOG_LEVEL", "logo.png"], prefix: "APP_" }, { LOG_LEVEL: "info" }),
    ).toEqual([
      { name: "APP_LOG_LEVEL", key: "LOG_LEVEL", value: "info", binary: false },
      { name: "APP_logo.png", key: "logo.png", value: undefined, binary: true },
    ])
  })

  test("a secret gives its key names, and values only once revealed", () => {
    expect(importedKeys({ keys: ["TOKEN"] })).toEqual([
      { name: "TOKEN", key: "TOKEN", value: undefined, binary: false },
    ])
    expect(importedKeys({ keys: ["TOKEN"] }, undefined, { TOKEN: { value: "t" } })).toEqual([
      { name: "TOKEN", key: "TOKEN", value: "t", binary: false },
    ])
  })

  test("a secret whose key names are unknown gives only its count", () => {
    expect(importedKeys({ keys: null })).toBeUndefined()
  })
})
