import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { providerState } from "@/lib/status"

const status = (code: number, reason: string): Schemas.Status => ({ code, reason, message: "" })

describe("an optional API's read", () => {
  test("is refused on a 403 and on a 401 for a credential the cluster no longer accepts", () => {
    expect(providerState(status(403, "Forbidden"))).toBe("refused")
    expect(providerState(status(401, "Unauthorized"))).toBe("refused")
  })

  test("is not installed on a 404 and failed on anything else", () => {
    expect(providerState(undefined)).toBe("installed")
    expect(providerState(status(404, "NotFound"))).toBe("not-installed")
    expect(providerState(status(500, "InternalError"))).toBe("failed")
  })
})
