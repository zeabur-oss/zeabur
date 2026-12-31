import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  draftable,
  dropChanges,
  editCount,
  leftAfter,
  mergeChanges,
  partOf,
  stagedDomains,
  stagedSettings,
} from "@/model/draft"

type Change = Schemas.Change

const workload = { kind: "Deployment", name: "api" } as Schemas.WorkloadRef
const env = (...pairs: [string, string][]): Change => ({
  op: "env",
  workload,
  changes: pairs.map(([name, value]) => ({ name, op: "set", value })),
})

describe("draft", () => {
  test("edits from different reads keep their own versions through review", () => {
    const data = (resourceVersion: string, key: string): Change => ({
      op: "data",
      kind: "Secret",
      name: "keys",
      resourceVersion,
      changes: [{ key, op: "set", value: "" }],
    })
    const first = data("v1", "a")
    const next = data("v2", "b")
    expect(mergeChanges([first], [next])).toEqual([first, next])
    expect(leftAfter([data("v2", "a")], [first])).toEqual([data("v2", "a")])
  })

  test("each edit belongs to one part of Configure", () => {
    expect(partOf(env(["A", "1"]))).toBe("variables")
    expect(partOf({ op: "scale", workload, replicas: 2 } as Change)).toBe("compute")
    expect(partOf({ op: "addDomain", workload, hostname: "a.example.com" })).toBe("networking")
  })

  test("a service title is a single draft edit, even when reset", () => {
    const reset = { op: "setServiceDisplayName", workload } as const
    expect(partOf(reset)).toBe("display-name")
    expect(mergeChanges([{ ...reset, displayName: "Cache" }], [reset])).toEqual([reset])
  })

  test("only changes with a part wait in the draft", () => {
    expect(draftable([env(["A", "1"])])).toBe(true)
    expect(draftable([])).toBe(false)
    expect(draftable([{ op: "restart", workload } as Change])).toBe(false)
  })

  test("a later edit of the same variable replaces the earlier one", () => {
    const merged = mergeChanges([env(["A", "1"], ["B", "2"])], [env(["A", "3"])])
    expect(merged).toHaveLength(1)
    const only = merged[0]
    expect(only?.op === "env" ? only.changes : []).toEqual([
      { op: "set", name: "B", value: "2" },
      { op: "set", name: "A", value: "3" },
    ])
    expect(editCount(merged)).toBe(2)
  })

  test("a later scale replaces the earlier one and counts once", () => {
    const merged = mergeChanges(
      [{ op: "scale", workload, replicas: 2 } as Change],
      [{ op: "scale", workload, replicas: 4 } as Change, env(["A", "1"])],
    )
    expect(merged.filter((c) => c.op === "scale")).toEqual([{ op: "scale", workload, replicas: 4 }])
    expect(editCount(merged)).toBe(2)
  })

  test("an edit taken back out leaves the rest staged", () => {
    const add: Change = { op: "addDomain", workload, hostname: "a.example.com" }
    const staged = mergeChanges([env(["A", "1"])], [add])
    expect(dropChanges(staged, [add])).toEqual([env(["A", "1"])])
  })

  test("a hostname of two routes is removed from both", () => {
    const from = (name: string): Change => ({
      op: "removeDomain",
      route: { kind: "Ingress", name } as Schemas.RouteRef,
      hostname: "shop.example.com",
    })
    expect(mergeChanges([from("web")], [from("web-api")])).toEqual([from("web"), from("web-api")])
  })

  test("a workload's staged domains: those added, and edits of its routes' hosts", () => {
    const other = { kind: "Deployment", name: "web" } as Schemas.WorkloadRef
    const route = { kind: "Ingress", name: "api" } as Schemas.RouteRef
    const { added, edits } = stagedDomains(
      [
        { op: "addDomain", workload, hostname: "a.example.com" },
        { op: "addDomain", workload: other, hostname: "b.example.com" },
        { op: "removeDomain", route, hostname: "old.example.com" },
        { op: "renameDomain", route: { ...route, name: "web" }, from: "c.example.com", to: "d" },
      ],
      workload,
      ["api"],
    )
    expect(added.map((c) => c.hostname)).toEqual(["a.example.com"])
    expect([...edits.keys()]).toEqual(["api/old.example.com"])
  })

  test("a domain's drawers wait in the draft, and a later setting replaces the earlier one", () => {
    const route = { kind: "Ingress", name: "api" } as Schemas.RouteRef
    const redirect = (to: string): Change => ({
      op: "redirect",
      route,
      hostname: "a.example.com",
      to,
    })
    const password: Change = { op: "basicAuth", route, user: { username: "u", password: "p" } }
    const pages: Change = { op: "maintenance", route, hostname: "b.example.com", enabled: true }
    const allow = (cidrs: string[]): Change => ({ op: "ipAllow", route, enabled: true, cidrs })
    expect(draftable([redirect("x"), password, pages, allow(["10.0.0.0/8"])])).toBe(true)
    const staged = mergeChanges(
      [redirect("x"), password, pages, allow(["10.0.0.0/8"])],
      [redirect("y"), allow(["192.0.2.1/32"])],
    )
    expect(staged).toEqual([redirect("y"), password, pages, allow(["192.0.2.1/32"])])
    expect(stagedSettings(staged, "api", "a.example.com")).toEqual([
      redirect("y"),
      password,
      allow(["192.0.2.1/32"]),
    ])
    expect(stagedSettings(staged, "web", "a.example.com")).toEqual([])
  })

  test("pages typed in two drawers become one change", () => {
    const merged = mergeChanges(
      [{ op: "errorPageHtml", maintenance: "<p>a</p>" }],
      [{ op: "errorPageHtml", badGateway: "<p>b</p>" }],
    )
    expect(merged).toEqual([
      { op: "errorPageHtml", maintenance: "<p>a</p>", badGateway: "<p>b</p>" },
    ])
  })
})

describe("what is left of the staged changes after an apply", () => {
  const scale = (replicas: number): Change => ({ op: "scale", workload, replicas })
  const add = (hostname: string): Change => ({ op: "addDomain", workload, hostname })

  test.each([
    ["what was applied goes", [scale(3)], [scale(3)], []],
    ["another edit stays", [scale(3), add("a.example.com")], [scale(3)], [add("a.example.com")]],
    ["the same edit with a new value stays", [scale(5)], [scale(3)], [scale(5)]],
    [
      "of a service's variables, the new and the changed stay",
      [env(["A", "1"], ["B", "3"], ["C", "4"])],
      [env(["A", "1"], ["B", "2"])],
      [env(["B", "3"], ["C", "4"])],
    ],
  ])("%s", (_, staged, applied, left) => {
    expect(leftAfter(staged, applied)).toEqual(left)
  })
})
