import type { Schemas } from "@/api/client"
import { listItems, unreadError, unusable } from "@/lib/status"
import { expired } from "@/model/api-tokens"
import { pendingInvitations, signInMethods, type Member } from "@/model/members"

/** What someone who manages members has to act on: who has neither a way to sign in nor an
 * invitation that still works, and the API tokens that expired. `unread` says that one may be
 * missing because a read failed. */
export function accessToFix(
  members: Pick<
    Schemas.MembersView,
    "items" | "invitations" | "apiTokens" | "errors" | "canManage" | "canManageTokens"
  >,
  now: number,
): { lockedOut: string[]; expiredTokens: string[]; unread: boolean } {
  const items = listItems(members.items)
  const invitations = listItems(members.invitations)
  // With a part unread, nobody can be said to have no way to sign in.
  const known = invitations && members.errors.length === 0 && !members.canManage.denied
  const errors = [
    ...(members.canManage.denied
      ? []
      : [...members.errors, unreadError(members.items), unreadError(members.invitations)]),
    members.canManageTokens.denied ? undefined : unreadError(members.apiTokens),
  ].filter((error) => error !== undefined)
  const invited = new Set(pendingInvitations(invitations ?? [], now).map((i) => i.username))
  const out = (m: Member) => !m.disabled && signInMethods(m) === 0 && !invited.has(m.username)
  const tokens = members.canManageTokens.denied ? [] : (listItems(members.apiTokens) ?? [])
  return {
    lockedOut: known && items ? items.filter(out).map((m) => m.username) : [],
    expiredTokens: tokens.filter((token) => expired(token.expiresAt, now)).map((t) => t.name),
    unread: unusable(errors).length > 0,
  }
}
