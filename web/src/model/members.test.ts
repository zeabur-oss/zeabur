import { describe, expect, it } from "bun:test"

import type { Problem } from "@/api/client"
import {
  addableTo,
  accessChanged,
  accessGains,
  accessLosses,
  accessSummary,
  chosenOf,
  filterMembers,
  grantableProjects,
  grantsOf,
  inviteTarget,
  isUsername,
  lacksProjectRole,
  linksOf,
  linkState,
  losses,
  memberName,
  membersHaveFilter,
  needLink,
  passkeyKept,
  pendingInvitations,
  pickerHasFilter,
  pickerProjects,
  projectPeople,
  signInMethods,
  sortMembers,
  strangers,
  writeCounts,
  type Invitation,
  type Member,
  type Passkey,
  type ProjectGrant,
  type ProjectRole,
} from "@/model/members"

const origin = { apiVersion: "identity.zeabur.com/v1alpha1", kind: "Credential", name: "c" }

const passkey = (id: string): Passkey => ({ id, synced: false, origin })

const member = (username: string, patch: Partial<Member> = {}): Member => ({
  id: `members/${username}`,
  username,
  groups: [],
  role: "member",
  disabled: false,
  passkeys: [passkey(`${username}-1`)],
  linked: [],
  sessions: 0,
  you: false,
  canRemove: true,
  canChangeAccess: true,
  origin: { ...origin, kind: "User", name: username },
  ...patch,
})

const link = (username: string, expiresAt = "2026-10-23T00:00:00Z"): Invitation => ({
  id: `members/invitations/${username}`,
  name: `inv-${username}`,
  username,
  expiresAt,
  newMember: true,
  origin,
})

describe("members", () => {
  it("has a filter once there are many", () => {
    expect(membersHaveFilter(10)).toBe(false)
    expect(membersHaveFilter(11)).toBe(true)
  })

  it("puts you first, then admins, then everyone by name", () => {
    const sorted = sortMembers([
      member("zed"),
      member("bob", { role: "admin" }),
      member("ada"),
      member("me", { you: true }),
    ])
    expect(sorted.map((m) => m.username)).toStrictEqual(["me", "bob", "ada", "zed"])
  })

  it("filters by every word, in names and groups", () => {
    const all = [
      member("ada", { displayName: "Ada Lovelace", groups: ["ops"] }),
      member("bob", { displayName: "Bob Chen" }),
    ]
    expect(filterMembers(all, "")).toStrictEqual(all)
    expect(filterMembers(all, "LOVE").map((m) => m.username)).toStrictEqual(["ada"])
    expect(filterMembers(all, "ops ada").map((m) => m.username)).toStrictEqual(["ada"])
    expect(filterMembers(all, "chen ada")).toHaveLength(0)
  })

  it("counts a password and linked accounts as ways to sign in", () => {
    const linked = { id: "c-g", provider: "GitHub", origin }
    const password = { id: "c-p", secondFactor: false, origin }
    expect(signInMethods(member("a", { passkeys: [] }))).toBe(0)
    expect(signInMethods(member("a", { passkeys: [], password }))).toBe(1)
    expect(signInMethods(member("a", { linked: [linked], password }))).toBe(3)
  })

  it("finds who needs a link: no way to sign in, no working link, not disabled", () => {
    const none = { passkeys: [] }
    const all = [
      member("ready"),
      member("waiting", none),
      member("lapsed", none),
      member("off", { ...none, disabled: true }),
    ]
    expect(needLink(all, [link("waiting")]).map((m) => m.username)).toStrictEqual(["lapsed"])
  })

  it("keeps a link for a name that no member has apart from the members' own", () => {
    const links = [link("ada"), link("ghost")]
    expect(linksOf(member("ada"), links)).toStrictEqual([link("ada")])
    expect(strangers([member("ada")], links)).toStrictEqual([link("ghost")])
  })

  it("keeps your own last passkey, never someone else's", () => {
    expect(passkeyKept(member("a", { you: true }))).toBe("last")
    expect(passkeyKept(member("a", { you: true, passkeys: [passkey("1"), passkey("2")] }))).toBe(
      undefined,
    )
    expect(passkeyKept(member("a"))).toBe(undefined)
  })

  it("says why links cannot be made or would not work", () => {
    expect(linkState({})).toBe("no-issuer")
    expect(linkState({ issuer: "https://id.example.com", accepted: false })).toBe("not-redeemed")
    expect(linkState({ issuer: "https://id.example.com" })).toBe("ready")
    expect(linkState({ issuer: "https://id.example.com", accepted: true })).toBe("ready")
  })

  it("checks user names as the User schema does", () => {
    for (const good of ["ada", "ada.lovelace", "a-1", "a".repeat(63)])
      expect(isUsername(good)).toBe(true)
    for (const bad of ["", "Ada", "ada_l", "-ada", "ada-", "a..b", "zeabur:ada", "a".repeat(64)])
      expect(isUsername(bad)).toBe(false)
  })

  it("tells a new user name from one that is taken", () => {
    const all = [member("ada")]
    expect(inviteTarget(all, " ada ")).toBe("existing")
    expect(inviteTarget(all, "cy")).toBe("new")
    expect(inviteTarget(all, "Cy")).toBe("invalid")
  })

  it("counts what a reset takes away", () => {
    const m = member("ada", {
      passkeys: [passkey("1"), passkey("2")],
      linked: [{ id: "g", provider: "GitHub", origin }],
      password: { id: "p", secondFactor: false, origin },
      sessions: 3,
    })
    expect(losses(m)).toStrictEqual({ passkeys: 2, linked: 1, password: true, sessions: 3 })
  })

  it("names a member by display name, else user name", () => {
    expect(memberName(member("ada", { displayName: " Ada " }))).toBe("Ada")
    expect(memberName(member("ada", { displayName: "  " }))).toBe("ada")
    expect(memberName(member("ada"))).toBe("ada")
  })

  it("leaves out expired invitations", () => {
    const now = Date.parse("2026-10-22T00:00:00Z")
    expect(
      pendingInvitations([link("cy", "2026-10-21T00:00:00Z"), link("cy")], now).map(
        (i) => i.expiresAt,
      ),
    ).toStrictEqual(["2026-10-23T00:00:00Z"])
  })
})

describe("project roles", () => {
  const grant = (project: string, role: ProjectRole): ProjectGrant => ({ project, role })

  it("sums up an admin, no roles, unknown roles and roles per project", () => {
    expect(accessSummary(member("ada", { role: "admin" }))).toStrictEqual({ kind: "admin" })
    expect(accessSummary(member("bob"))).toStrictEqual({ kind: "unknown" })
    expect(accessSummary(member("bob", { projects: [] }))).toStrictEqual({ kind: "none" })
    expect(
      accessSummary(
        member("bob", { projects: [grant("shop", "viewer"), grant("blog", "developer")] }),
      ),
    ).toStrictEqual({
      kind: "projects",
      roles: [
        { role: "developer", named: ["blog"], count: 1 },
        { role: "viewer", named: ["shop"], count: 1 },
      ],
    })
  })

  it("names up to three projects in a role, and counts more", () => {
    const names = ["a", "b", "c", "d"]
    const few = accessSummary(
      member("cy", { projects: names.slice(0, 3).map((n) => grant(n, "viewer")) }),
    )
    expect(few).toStrictEqual({
      kind: "projects",
      roles: [{ role: "viewer", named: ["a", "b", "c"], count: 3 }],
    })
    const many = accessSummary(member("cy", { projects: names.map((n) => grant(n, "viewer")) }))
    expect(many).toStrictEqual({
      kind: "projects",
      roles: [{ role: "viewer", named: [], count: 4 }],
    })
  })

  it("names projects by their display name, in that order, else by namespace", () => {
    const titles: Record<string, string> = { "zeabur-e2e": "Shop", blog: "Another blog" }
    const summary = accessSummary(
      member("cy", {
        projects: [grant("zeabur-e2e", "viewer"), grant("blog", "viewer"), grant("api", "viewer")],
      }),
      (project) => titles[project] ?? project,
    )
    expect(summary).toStrictEqual({
      kind: "projects",
      roles: [{ role: "viewer", named: ["Another blog", "Shop", "api"], count: 3 }],
    })
  })

  it("lists who can open a project: admins and members with a role in it", () => {
    const people = projectPeople(
      [
        member("dan", { projects: [{ project: "blog", role: "developer" }] }),
        member("carol", { projects: [{ project: "shop", role: "viewer" }] }),
        member("alice", { role: "admin" }),
        member("eve", { projects: null }),
      ],
      "shop",
    )
    expect(people.map((p) => [p.member.username, p.role])).toStrictEqual([
      ["alice", "admin"],
      ["carol", "viewer"],
    ])
  })

  it("offers to a project the members it can give a role: no admin, nobody who has one", () => {
    const offered = addableTo(
      [
        member("dan", { projects: [{ project: "blog", role: "developer" }] }),
        member("carol", { projects: [{ project: "shop", role: "viewer" }] }),
        member("alice", { role: "admin" }),
        member("bob"),
        // Their roles were not read: a role would replace ones nobody saw.
        member("eve", { projects: null, canChangeAccess: false }),
      ],
      "shop",
    )
    expect(offered.map((m) => m.username)).toStrictEqual(["bob", "dan"])
  })

  it("offers projects, other namespaces on request, and keeps one already held", () => {
    const projects = [
      { name: "shop", system: false, adopted: true },
      { name: "kube-system", system: true, adopted: false },
      { name: "default", system: false, adopted: false },
      { name: "blog", system: false, adopted: true },
    ]
    expect(grantableProjects(projects)).toStrictEqual(["blog", "shop"])
    expect(grantableProjects(projects, [], true)).toStrictEqual(["blog", "default", "shop"])
    expect(grantableProjects(projects, ["gone", "shop"])).toStrictEqual(["blog", "gone", "shop"])
  })

  it("filters the picker without hiding a chosen project", () => {
    const chosen = new Map<string, ProjectRole>([["blog", "viewer"]])
    expect(pickerProjects(["blog", "shop", "shop-api"], chosen, " Shop")).toStrictEqual([
      "blog",
      "shop",
      "shop-api",
    ])
    expect(pickerProjects(["blog", "shop"], chosen, "api")).toStrictEqual(["blog"])
    expect(pickerProjects(["a", "b", "c"], chosen, "", new Set(["c"]))).toStrictEqual([
      "c",
      "a",
      "b",
    ])
    const title = (project: string) => (project === "zeabur-e2e" ? "Shop" : project)
    expect(
      pickerProjects(["blog", "zeabur-e2e"], new Map(), "shop", new Set(), title),
    ).toStrictEqual(["zeabur-e2e"])
    expect(pickerHasFilter(7)).toBe(false)
    expect(pickerHasFilter(8)).toBe(true)
  })

  it("turns a choice into a request and a member's roles back into a choice", () => {
    const chosen = chosenOf(
      member("bob", { projects: [grant("shop", "developer"), grant("blog", "viewer")] }),
    )
    expect(grantsOf(chosen)).toStrictEqual([grant("blog", "viewer"), grant("shop", "developer")])
    expect(chosenOf(member("bob")).size).toBe(0)
  })

  it("names what a change of access gives", () => {
    const bob = member("bob", { projects: [grant("shop", "viewer"), grant("blog", "viewer")] })
    expect(
      accessGains(
        bob,
        false,
        new Map([
          ["shop", "developer"],
          ["blog", "viewer"],
          ["api", "viewer"],
        ]),
      ),
    ).toStrictEqual({ admin: false, added: [grant("api", "viewer")], raised: ["shop"] })
    expect(accessGains(undefined, false, new Map([["shop", "developer"]])).added).toStrictEqual([
      grant("shop", "developer"),
    ])
    expect(accessGains(bob, true, new Map()).admin).toBe(true)
    expect(accessGains(member("ada", { role: "admin" }), true, new Map()).admin).toBe(false)
  })

  it("sees a change of access in any role, and none in the same roles", () => {
    const bob = member("bob", { projects: [grant("shop", "developer"), grant("blog", "viewer")] })
    const held = chosenOf(bob)
    expect(accessChanged(bob, false, new Map([...held].toReversed()))).toBe(false)
    expect(accessChanged(bob, false, new Map(held).set("shop", "viewer"))).toBe(true)
    expect(accessChanged(bob, false, new Map(held).set("lab", "viewer"))).toBe(true)
    expect(accessChanged(bob, true, held)).toBe(true)
    expect(accessChanged(member("ada", { role: "admin" }), true, held)).toBe(false)
  })

  it("counts a plan's writes", () => {
    expect(writeCounts(["delete", "create", "delete"])).toStrictEqual({
      create: 1,
      patch: 0,
      delete: 2,
    })
  })

  it("names what a change of access takes away", () => {
    const bob = member("bob", { projects: [grant("shop", "developer"), grant("blog", "viewer")] })
    expect(accessLosses(bob, false, new Map([["shop", "viewer"]]))).toStrictEqual({
      admin: false,
      removed: ["blog"],
      lowered: ["shop"],
    })
    expect(accessLosses(bob, true, new Map())).toStrictEqual({
      admin: false,
      removed: [],
      lowered: [],
    })
    expect(accessLosses(member("ada", { role: "admin" }), false, new Map()).admin).toBe(true)
  })

  it("tells a member without a role apart from an admin or a kubeconfig refused", () => {
    const refused = {
      type: "/problems/forbidden",
      title: "Forbidden",
      status: 403,
      detail: "",
      fix: "",
      kind: "forbidden",
      kubernetes: { code: 403, reason: "Forbidden", message: "" },
    } as Problem
    const bob = { member: true, admin: false }
    expect(lacksProjectRole(refused, bob)).toBe(true)
    expect(lacksProjectRole(refused, { member: true, admin: true })).toBe(false)
    expect(lacksProjectRole(refused, { member: false, admin: false })).toBe(false)
    expect(lacksProjectRole(refused, undefined)).toBe(false)
    expect(lacksProjectRole({ ...refused, kind: "unavailable", kubernetes: undefined }, bob)).toBe(
      false,
    )
  })
})
