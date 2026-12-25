import { describe, expect, it } from "bun:test"

import type { Schemas } from "@/api/client"
import { signInChange } from "@/model/sign-in"

const setting = (adminSignIn: Schemas.AdminSignIn) =>
  ({ teams: "single", adminSignIn }) as Schemas.SignInSetting

describe("signInChange", () => {
  it("sends the idle time alone when only that was chosen", () => {
    const teams = { teams: "multiple" } as const
    // The last one: somebody else turned security keys on while the form was open.
    for (const now of ["two-factor", "passkey", "device-bound-passkey"] as const)
      expect(signInChange(setting(now), teams)).toEqual(teams)
  })

  it("sends the switch when it was changed", () => {
    const on = { adminSignIn: "device-bound-passkey" } as const
    const off = { adminSignIn: "two-factor" } as const
    expect(signInChange(setting("passkey"), on)).toEqual(on)
    expect(signInChange(setting("device-bound-passkey"), off)).toEqual(off)
  })

  it("keeps what was set by hand when the switch is off again", () => {
    for (const now of ["any", "passkey"] as const)
      expect(signInChange(setting(now), { adminSignIn: "two-factor" })).toEqual({})
  })
})
