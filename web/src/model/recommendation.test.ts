import { describe, expect, test } from "bun:test"

import { suggestionFor } from "@/model/recommendation"

const typed = { cpuRequest: "100m", memoryRequest: "128Mi" }

describe("a suggested request", () => {
  test("fills the fields it names and keeps the others", () => {
    expect(suggestionFor({ container: "web", cpu: "35m" }, typed)).toStrictEqual({
      cpu: "35m",
      memory: undefined,
      next: { cpuRequest: "35m", memoryRequest: "128Mi" },
    })
  })

  test("is hidden once the fields hold it, in any form they take", () => {
    const suggested = { container: "web", cpu: "100m", memory: "128Mi" }
    expect(suggestionFor(suggested, typed)).toBeUndefined()
    expect(
      suggestionFor(suggested, { cpuRequest: "0.1", memoryRequest: "128 MiB" }),
    ).toBeUndefined()
  })

  test("is nothing without a measured amount", () => {
    expect(suggestionFor(undefined, typed)).toBeUndefined()
    expect(suggestionFor({ container: "web" }, typed)).toBeUndefined()
  })
})
