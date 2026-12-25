import { describe, expect, it } from "bun:test"

import type { Schemas } from "@/api/client"
import { accessToFix } from "@/model/home-access"
import type { Invitation, Member } from "@/model/members"

const origin = { apiVersion: "identity.zeabur.com/v1alpha1", kind: "User", name: "ana" }

const member = (username: string, patch: Partial<Member> = {}): Member => ({
  id: `members/${username}`,
  username,
  groups: [],
  role: "member",
  disabled: false,
  passkeys: [{ id: `${username}-1`, synced: false, origin }],
  linked: [],
  sessions: 0,
  you: false,
  canRemove: true,
  canChangeAccess: true,
  origin,
  ...patch,
})

describe("accessToFix", () => {
  const now = Date.parse("2026-10-26T09:00:00Z")
  const past = "2026-10-26T08:00:00Z"
  const later = "2026-10-26T10:00:00Z"
  const invited = (username: string, expiresAt: string): Invitation => ({
    id: `members/invitations/${username}`,
    name: username,
    username,
    expiresAt,
    newMember: true,
    origin,
  })
  const token = (name: string, expiresAt: string) =>
    ({ name, expiresAt }) as Partial<Schemas.ApiTokenView> as Schemas.ApiTokenView
  type Members = Parameters<typeof accessToFix>[0]
  const toFix = (some: Partial<Members>) =>
    accessToFix(
      {
        items: { items: [member("ana", { passkeys: [] }), member("bo")] },
        invitations: { items: [] },
        apiTokens: { items: [token("old", past), token("ci", later)] },
        errors: [],
        canManage: { allowed: true },
        canManageTokens: { allowed: true },
        ...some,
      },
      now,
    )

  it("names who cannot sign in once their invitation has expired", () => {
    expect(toFix({ invitations: { items: [invited("ana", later)] } }).lockedOut).toEqual([])
    expect(toFix({ invitations: { items: [invited("ana", past)] } }).lockedOut).toEqual(["ana"])
  })

  it("leaves out a disabled member, who cannot sign in on purpose", () => {
    const items = { items: [member("ana", { passkeys: [], disabled: true })] }
    expect(toFix({ items }).lockedOut).toEqual([])
  })

  it("says nobody is locked out while a part is unread, and that it is unread", () => {
    const error = { code: 500 } as Schemas.Status
    expect(toFix({ errors: [error] })).toMatchObject({ lockedOut: [], unread: true })
    expect(toFix({ items: { error } })).toMatchObject({ lockedOut: [], unread: true })
    expect(toFix({ invitations: { error } })).toMatchObject({ lockedOut: [], unread: true })
    expect(toFix({ apiTokens: { error } })).toMatchObject({ expiredTokens: [], unread: true })
    expect(toFix({}).unread).toBe(false)
  })

  it("does not count as unread what the person may not read or manage", () => {
    const refused = { code: 403 } as Schemas.Status
    expect(toFix({ errors: [refused], apiTokens: { error: refused } }).unread).toBe(false)
    const error = { code: 500 } as Schemas.Status
    const denied = { allowed: false, denied: true }
    expect(toFix({ canManageTokens: denied, apiTokens: { error } }).unread).toBe(false)
    expect(toFix({ canManage: denied, invitations: { error } }).unread).toBe(false)
  })

  it("names the tokens that expired", () => {
    expect(toFix({}).expiredTokens).toEqual(["old"])
  })

  it("has nothing for someone who may not manage them", () => {
    const denied = { allowed: false, denied: true }
    expect(toFix({ canManage: denied, canManageTokens: denied })).toEqual({
      lockedOut: [],
      expiredTokens: [],
      unread: false,
    })
  })
})
