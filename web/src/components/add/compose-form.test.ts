import { describe, expect, test } from "bun:test"

import { providerStates } from "@/components/add/compose-form"

describe("what a Compose file can turn into", () => {
  test("object storage, unless its template cannot make a store yet", () => {
    const states = (blocked: boolean) => providerStates([], {}, () => blocked)
    expect(states(false).objectStorage).toBeDefined()
    expect(states(true).objectStorage).toBeUndefined()
  })
})
