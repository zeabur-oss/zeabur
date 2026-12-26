import type { Problem, Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { listItems } from "@/lib/status"
import { isRefusal } from "@/model/problem"
import { fits } from "@/model/rules"

export type Member = Schemas.MemberView
export type Passkey = Schemas.PasskeyView
export type Invitation = Schemas.InvitationView
export type SetupLinks = Schemas.SetupLinks

/** From this many members the list has a filter. */
const FILTER_FROM = 11

export const membersHaveFilter = (count: number): boolean => count >= FILTER_FROM

/** You first, then admins, then everyone by name. */
export function sortMembers(members: readonly Member[]): Member[] {
  const rank = (m: Member) => (m.you ? 0 : m.role === "admin" ? 1 : 2)
  return members.toSorted((a, b) => rank(a) - rank(b) || a.username.localeCompare(b.username))
}

/** The member who asks; nothing when the members could not be read. */
export const yourself = (members?: Pick<Schemas.MembersView, "items">): Member | undefined =>
  listItems(members?.items)?.find((member) => member.you)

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

/** Members who can be given a role in `project`: no admin, who can open every project, and nobody
 * who has a role in it. */
export const addableTo = (members: readonly Member[], project: string): Member[] =>
  sortMembers(members).filter(
    (m) =>
      m.role !== "admin" &&
      m.canChangeAccess &&
      !m.projects?.some((grant) => grant.project === project),
  )

/** The links that still work; nothing when they could not be read. */
export function workingLinks(view: Schemas.MembersView): Invitation[] | undefined {
  const links = listItems(view.invitations)
  return links && pendingInvitations(links, Date.now())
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

/** The links made for a member. */
export const linksOf = (
  member: Pick<Member, "username">,
  links: readonly Invitation[],
): Invitation[] => links.filter((link) => link.username === member.username)

/** Members who cannot sign in and have no link to set it up. A disabled account cannot use one. */
export const needLink = (members: readonly Member[], links: readonly Invitation[]): Member[] =>
  sortMembers(members).filter(
    (m) => !m.disabled && signInMethods(m) === 0 && linksOf(m, links).length === 0,
  )

/** Links for names that no member has. */
export function strangers(
  members: readonly Pick<Member, "username">[],
  links: readonly Invitation[],
): Invitation[] {
  const known = new Set(members.map((m) => m.username))
  return links.filter((link) => !known.has(link.username))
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
export function losses(member: Member): {
  passkeys: number
  linked: number
  password: boolean
  sessions: number
} {
  return {
    passkeys: member.passkeys.length,
    linked: member.linked.length,
    password: member.password != null,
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
  chosen: Pick<ReadonlySet<string>, "has">,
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

/** Whether `admin` and `chosen` differ from what the member has. */
export function accessChanged(
  member: Pick<Member, "role" | "projects">,
  admin: boolean,
  chosen: ReadonlyMap<string, ProjectRole>,
): boolean {
  if (admin !== (member.role === "admin")) return true
  if (admin) return false
  const held = member.projects ?? []
  return held.length !== chosen.size || held.some((p) => chosen.get(p.project) !== p.role)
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
