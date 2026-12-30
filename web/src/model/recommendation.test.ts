import { describe, expect, test } from "bun:test"

import { suggestionFor } from "@/model/recommendation"

const typed = { cpuRequest: "100m", memoryRequest: "128Mi", cpuLimit: "", memoryLimit: "" }

describe("a suggested request", () => {
  test("fills the fields it names and keeps the others", () => {
    expect(suggestionFor({ container: "web", cpu: "35m" }, typed)).toStrictEqual({
      cpu: "35m",
      memory: undefined,
      next: { cpuRequest: "35m", memoryRequest: "128Mi" },
      raise: [],
      exceeds: undefined,
    })
  })

  test("is hidden once the fields hold it, in any form they take", () => {
    const suggested = { container: "web", cpu: "100m", memory: "128Mi" }
    expect(suggestionFor(suggested, typed)).toBeUndefined()
    expect(
      suggestionFor(suggested, { ...typed, cpuRequest: "0.1", memoryRequest: "128 MiB" }),
    ).toBeUndefined()
  })

  test("names the maximums it is above", () => {
    const suggested = { container: "web", cpu: "300m", memory: "512Mi" }
    const below = { ...typed, cpuLimit: "500m", memoryLimit: "256Mi" }
    expect(suggestionFor(suggested, below)?.raise).toEqual(["memoryLimit"])
    expect(suggestionFor(suggested, { ...below, cpuLimit: "200m" })?.raise).toEqual([
      "cpuLimit",
      "memoryLimit",
    ])
  })

  test("says when it is above the most a container of the project can have", () => {
    const suggested = { container: "web", memory: "512Mi" }
    expect(suggestionFor(suggested, typed, 256 * 1024 ** 2)?.exceeds).toBe(256 * 1024 ** 2)
    expect(suggestionFor(suggested, typed, 512 * 1024 ** 2)?.exceeds).toBeUndefined()
  })

  test("is nothing without a measured amount", () => {
    expect(suggestionFor(undefined, typed)).toBeUndefined()
    expect(suggestionFor({ container: "web" }, typed)).toBeUndefined()
  })
})
