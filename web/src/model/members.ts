import type { Problem, Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { isRefusal } from "@/model/problem"
import { listItems, unreadError, unusable } from "@/lib/status"
import { expired } from "@/model/api-tokens"
import { fits } from "@/model/rules"

export type Member = Schemas.MemberView
export type Passkey = Schemas.PasskeyView
export type Invitation = Schemas.InvitationView
export type SetupLinks = Schemas.SetupLinks

/** Above this many members the list is a table with a filter. */
const TABLE_FROM = 11

/** How the list is laid out: one line per member, or a filterable table. */
export function membersLayout(count: number): "empty" | "list" | "table" {
  if (count === 0) return "empty"
  return count >= TABLE_FROM ? "table" : "list"
}

/** You first, then admins, then everyone by name. */
export function sortMembers(members: readonly Member[]): Member[] {
  const rank = (m: Member) => (m.you ? 0 : m.role === "admin" ? 1 : 2)
  return members.toSorted((a, b) => rank(a) - rank(b) || a.username.localeCompare(b.username))
}

/** Who can open `project`, sorted as the members list is: admins, and members with a role in it. */
export function projectPeople(
  members: readonly Member[],
  project: string,
): { member: Member; role: "admin" | ProjectRole }[] {
  return sortMembers(members).flatMap(
    (member): { member: Member; role: "admin" | ProjectRole }[] => {
      if (member.role === "admin") return [{ member, role: "admin" }]
      const grant = member.projects?.find((p) => p.project === project)
      return grant ? [{ member, role: grant.role }] : []
    },
  )
}

/** Members whose user name, display name or group holds every word of `query`. */
export function filterMembers(members: readonly Member[], query: string): Member[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  if (words.length === 0) return [...members]
  return members.filter((m) => {
    const text = [m.username, m.displayName ?? "", ...m.groups].join(" ").toLowerCase()
    return words.every((word) => text.includes(word))
  })
}

/** How many ways a member can sign in: each passkey, each linked account and a password. */
export function signInMethods(member: Pick<Member, "passkeys" | "linked" | "password">): number {
  return member.passkeys.length + member.linked.length + (member.password ? 1 : 0)
}

/** Whether a member cannot sign in yet, or is one lost sign-in method away from that. */
export function signInWarning(
  member: Pick<Member, "passkeys" | "linked" | "password">,
): "cannot" | "single" | undefined {
  const count = signInMethods(member)
  if (count === 0) return "cannot"
  return count === 1 ? "single" : undefined
}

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
  const invitations = listItems(members.invitations)
  // With a part unread, nobody can be said to have no way to sign in.
  const known = invitations && members.errors.length === 0 && !members.canManage.denied
  const errors = [
    ...(members.canManage.denied ? [] : [...members.errors, unreadError(members.invitations)]),
    members.canManageTokens.denied ? undefined : unreadError(members.apiTokens),
  ].filter((error) => error !== undefined)
  const invited = new Set(pendingInvitations(invitations ?? [], now).map((i) => i.username))
  const out = (m: Member) =>
    !m.disabled && signInWarning(m) === "cannot" && !invited.has(m.username)
  const tokens = members.canManageTokens.denied ? [] : (listItems(members.apiTokens) ?? [])
  return {
    lockedOut: known ? members.items.filter(out).map((m) => m.username) : [],
    expiredTokens: tokens.filter((token) => expired(token.expiresAt, now)).map((t) => t.name),
    unread: unusable(errors).length > 0,
  }
}

/** One passkey is one lost device away from being locked out. */
export function needsBackup(member: Pick<Member, "passkeys">): boolean {
  return member.passkeys.length === 1
}

/** Why a passkey may not be removed by the person asking, or nothing when it may. Your own last
 * passkey stays, as the server also refuses. */
export function passkeyKept(member: Pick<Member, "you" | "passkeys">): "last" | undefined {
  return member.you && member.passkeys.length <= 1 ? "last" : undefined
}

/** Whether setup links can be made, and whether they work once made. */
export function linkState(links: SetupLinks): "ready" | "no-issuer" | "not-redeemed" {
  if (!links.issuer) return "no-issuer"
  return links.accepted === false ? "not-redeemed" : "ready"
}

/** A Zeabur Identity user name, as its `User` schema takes it. */
export const isUsername = (name: string): boolean =>
  fits(name, rules["MemberChange.invite.username"])

/** What typing a user name into the invitation leads to. */
export function inviteTarget(
  members: readonly Member[],
  username: string,
): "invalid" | "new" | "existing" {
  const name = username.trim()
  if (!isUsername(name)) return "invalid"
  return members.some((m) => m.username === name) ? "existing" : "new"
}

/** What a reset or a removal takes away from a member, for its confirmation. */
export function losses(member: Member): { passkeys: number; linked: number; sessions: number } {
  return {
    passkeys: member.passkeys.length,
    linked: member.linked.length,
    sessions: member.sessions,
  }
}

/** The name a member goes by: their display name, else their user name. */
export function memberName(member: Pick<Member, "username" | "displayName">): string {
  return member.displayName?.trim() || member.username
}

export type ProjectRole = Schemas.ProjectRole
export type ProjectGrant = Schemas.ProjectGrant

/** Up to this many projects are named in a role; more become a count. */
const NAMED_UP_TO = 3

/** A member's rights at a glance: admin, a role per project, none, or not known (the member roles
 * are off or their bindings could not be read). Developer comes before Viewer. */
export type AccessSummary =
  | { kind: "admin" }
  | { kind: "unknown" }
  | { kind: "none" }
  | {
      kind: "projects"
      roles: { role: ProjectRole; named: string[]; count: number }[]
    }

/** `title` names a project as the sidebar does (its display name, else its namespace). */
export function accessSummary(
  member: Pick<Member, "role" | "projects">,
  title: (project: string) => string = (project) => project,
): AccessSummary {
  if (member.role === "admin") return { kind: "admin" }
  const projects = member.projects
  if (projects == null) return { kind: "unknown" }
  if (projects.length === 0) return { kind: "none" }
  const roles = (["developer", "viewer"] as const).flatMap((role) => {
    const names = projects
      .filter((p) => p.role === role)
      .map((p) => title(p.project))
      .toSorted()
    if (names.length === 0) return []
    return [{ role, named: names.length <= NAMED_UP_TO ? names : [], count: names.length }]
  })
  return { kind: "projects", roles }
}

/** The projects a role can be given in, by name: Zeabur's projects (with `others`, every namespace
 * but Kubernetes' own), and those the member already has a role in, so a role in a project since
 * deleted can still be taken away. */
export function grantableProjects(
  projects: readonly { name: string; system: boolean; adopted: boolean }[],
  held: Iterable<string> = [],
  others = false,
): string[] {
  const names = new Set(
    projects.filter((p) => !p.system && (others || p.adopted)).map((p) => p.name),
  )
  for (const name of held) names.add(name)
  return [...names].toSorted()
}

/** Above this many projects the picker gets a filter. */
const PICKER_FILTER_FROM = 8

export function pickerHasFilter(count: number): boolean {
  return count >= PICKER_FILTER_FROM
}

/** Projects whose namespace or `title` holds `query`, and every chosen one, so a filter never hides a choice. Those
 * in `first` (the roles held when the picker opened) lead, so a held role is seen without
 * scrolling and a click never moves a row. */
export function pickerProjects(
  names: readonly string[],
  chosen: ReadonlyMap<string, ProjectRole>,
  query: string,
  first: ReadonlySet<string> = new Set(),
  title: (project: string) => string = (project) => project,
): string[] {
  const q = query.trim().toLowerCase()
  return names
    .filter((name) => chosen.has(name) || name.includes(q) || title(name).toLowerCase().includes(q))
    .toSorted((a, b) => Number(first.has(b)) - Number(first.has(a)))
}

/** The request for a choice of projects, in name order. */
export function grantsOf(chosen: ReadonlyMap<string, ProjectRole>): ProjectGrant[] {
  return [...chosen]
    .map(([project, role]) => ({ project, role }))
    .toSorted((a, b) => a.project.localeCompare(b.project))
}

/** A member's current roles, to start a change from. */
export function chosenOf(member: Pick<Member, "projects">): Map<string, ProjectRole> {
  return new Map((member.projects ?? []).map((p) => [p.project, p.role]))
}

/** What a change of access takes away, for its warning: admin rights, every role in `removed`, and
 * the changes in `lowered` (Developer to Viewer). */
export function accessLosses(
  member: Pick<Member, "role" | "projects">,
  admin: boolean,
  chosen: ReadonlyMap<string, ProjectRole>,
): { admin: boolean; removed: string[]; lowered: string[] } {
  const held = admin ? [] : (member.projects ?? [])
  return {
    admin: member.role === "admin" && !admin,
    removed: held.filter((p) => !chosen.has(p.project)).map((p) => p.project),
    lowered: held
      .filter((p) => p.role === "developer" && chosen.get(p.project) === "viewer")
      .map((p) => p.project),
  }
}

/** What a change of access gives, for the plan's sentences: admin rights, a role in each project
 * in `added`, and the projects in `raised` (Viewer to Developer). A new member holds nothing. */
export function accessGains(
  member: Pick<Member, "role" | "projects"> | undefined,
  admin: boolean,
  chosen: ReadonlyMap<string, ProjectRole>,
): { admin: boolean; added: ProjectGrant[]; raised: string[] } {
  const held = new Map((member?.projects ?? []).map((p) => [p.project, p.role]))
  if (admin) return { admin: member?.role !== "admin", added: [], raised: [] }
  return {
    admin: false,
    added: grantsOf(chosen).filter((g) => !held.has(g.project)),
    raised: grantsOf(chosen)
      .filter((g) => g.role === "developer" && held.get(g.project) === "viewer")
      .map((g) => g.project),
  }
}

/** How many writes of each action a plan has. */
export function writeCounts(actions: readonly ("create" | "patch" | "delete")[]): {
  create: number
  patch: number
  delete: number
} {
  const counts = { create: 0, patch: 0, delete: 0 }
  for (const action of actions) counts[action] += 1
  return counts
}

/** Whether a refused project is one a Zeabur Identity member has no role in: they are told an
 * admin can give them one. An admin, or someone signed in with a kubeconfig, sees the refusal
 * and its rule instead. */
export function lacksProjectRole(
  problem: Problem,
  whoami: Pick<Schemas.WhoAmI, "member" | "admin"> | undefined,
): boolean {
  if (!whoami?.member || whoami.admin) return false
  return isRefusal(problem)
}

/** Pending invitations still worth showing at `now`. */
export function pendingInvitations(invitations: readonly Invitation[], now: number): Invitation[] {
  return invitations.filter((i) => Date.parse(i.expiresAt) > now)
}
