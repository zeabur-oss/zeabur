import { describe, expect, test } from "bun:test"

import { providerStates } from "@/components/add/compose-drawer"
import { engineTemplates } from "@/test/fixtures"

describe("what a Compose file can turn into", () => {
  const store = {}
  const unblocked = () => false

  test("object storage, once Zeabur has the SeaweedFS template a new store starts from", () => {
    expect(providerStates([], store, engineTemplates(), unblocked).objectStorage).toBeDefined()
    expect(providerStates([], store, [], unblocked).objectStorage).toBeUndefined()
  })
})
