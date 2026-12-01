import { afterEach, describe, expect, test } from "bun:test"
import * as z from "zod/mini"

import { persisted } from "@/lib/stores"

const storage = (value: string | null) => {
  const written: Record<string, string> = {}
  Object.assign(globalThis, {
    window: {
      localStorage: {
        getItem: () => value,
        setItem: (key: string, saved: string) => void (written[key] = saved),
      },
    },
  })
  return written
}

afterEach(() => {
  Reflect.deleteProperty(globalThis, "window")
})

const shape = z.object({ cluster: z.optional(z.string()) })

describe("a store kept in the browser", () => {
  test("a saved value comes back", () => {
    storage(`{"cluster":"home"}`)
    expect(persisted("k", shape, {}).get()).toEqual({ cluster: "home" })
  })

  test.each([
    ["nothing saved", null],
    ["not JSON", "{"],
    ["not an object", "3"],
    ["a field of the wrong type", `{"cluster":7}`],
  ])("%s gives the initial value", (_, saved) => {
    storage(saved)
    expect(persisted("k", shape, { cluster: "start" }).get()).toEqual({ cluster: "start" })
  })

  test("a new value is kept and saved", () => {
    const written = storage(null)
    const value = persisted("k", shape, {})
    value.set({ cluster: "home" })
    expect(value.get()).toEqual({ cluster: "home" })
    expect(written).toEqual({ k: `{"cluster":"home"}` })
  })
})
