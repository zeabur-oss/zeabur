import { describe, expect, it } from "bun:test"

import type { Schemas } from "@/api/client"
import { signInChange } from "@/model/sign-in"

const setting = (over: Partial<Schemas.SignInSetting> = {}) =>
  ({
    teams: "single",
    adminSignIn: "two-factor",
    adminAal3: false,
    adminAal3Unread: false,
    ...over,
  }) as Schemas.SignInSetting

describe("signInChange", () => {
  it("sends the idle time alone when only that was chosen", () => {
    const teams = { teams: "multiple" } as const
    expect(signInChange(setting(), teams)).toEqual(teams)
    expect(signInChange(setting({ adminAal3Unread: true }), teams)).toEqual(teams)
    // Somebody else turned security keys on while the form was open.
    const on = setting({ adminSignIn: "device-bound-passkey", adminAal3: true })
    expect(signInChange(on, teams)).toEqual(teams)
  })

  it("sends the switch when it was changed, not when it is back where it was", () => {
    expect(signInChange(setting(), { adminAal3: true })).toEqual({ adminAal3: true })
    expect(signInChange(setting(), { adminAal3: false })).toEqual({})
  })

  it("keeps security keys off when a choice that is not in effect is saved as it is", () => {
    const unread = setting({ adminAal3Unread: true })
    expect(signInChange(unread, {})).toEqual({ adminAal3: false })
    expect(signInChange(unread, { teams: "multiple", adminAal3: false })).toEqual({
      teams: "multiple",
      adminAal3: false,
    })
  })
})
