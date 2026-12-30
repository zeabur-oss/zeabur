import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { rowsOf, skipChange, stepOf, suggestionsOf, warningsAbout } from "@/model/suggestions"
import { listedGap, project as projectOf, service } from "@/test/fixtures"

const project = projectOf({
  services: ["cache", "db", "queue"].map((name) => service({ name })),
})

/** A database whose data is on no disk. */
const unsaved = (name: string) =>
  listedGap({ about: `Deployment/${name}`, service: `Deployment/${name}` })

const rowOf = (...gaps: Schemas.ListedGap[]) => {
  const [row] = rowsOf(gaps, project)
  if (!row) throw new Error("no row")
  return row
}
const step = (...gaps: Schemas.ListedGap[]) => stepOf(rowOf(...gaps), "shop")

describe("rowsOf", () => {
  test("services with the same problem are one row", () => {
    const rows = rowsOf([unsaved("cache"), unsaved("db"), unsaved("queue")], project)
    expect(rows).toMatchObject([
      { rule: "ephemeral-data", names: ["cache", "db", "queue"], noun: "service" },
    ])
  })

  test("two containers of one service name it once", () => {
    expect(rowsOf([unsaved("db"), unsaved("db")], project)[0]?.names).toStrictEqual(["db"])
  })

  test("the finding for a whole project names its services", () => {
    const gap = listedGap({
      rule: "no-network-policy",
      message: { key: "gap.noNetworkPolicy", params: { services: "cache,db" } },
      fix: { type: "limitConnections" },
    })
    expect(rowOf(gap)).toMatchObject({ names: ["cache", "db"], noun: "service" })
  })
})

test("suggestions leave out what is broken and put lost data first", () => {
  const gaps = [
    listedGap({ rule: "pod-security-warn", group: "security" }),
    listedGap({ rule: "paused-rollout", group: "broken" }),
    listedGap({ rule: "database-without-backup", group: "dataLoss" }),
    unsaved("db"),
  ]
  expect(suggestionsOf(gaps, project).map((row) => row.rule)).toStrictEqual([
    "ephemeral-data",
    "database-without-backup",
    "pod-security-warn",
  ])
})

describe("stepOf", () => {
  const volume = (claim: string, fix: Schemas.Fix) =>
    listedGap({
      rule: "volume-without-backup",
      about: `PersistentVolumeClaim/${claim}`,
      fix,
    })

  test("several findings that need one component install it", () => {
    const k8up = { type: "installComponent", component: "k8up" } as const
    expect(step(volume("a", k8up), volume("b", k8up))).toStrictEqual({
      as: "install",
      component: "k8up",
    })
  })

  test("several volumes without backups open the backups", () => {
    const gaps = ["a", "b"].map((claim) => volume(claim, { type: "backUpVolume", claim }))
    expect(step(...gaps)).toStrictEqual({ as: "backups" })
  })

  test("a deletion that waits for Zeabur Builder is finished from its row", () => {
    const gap = listedGap({
      rule: "build-not-deleted",
      fix: { type: "finishBuildDeletion", build: "web" },
    })
    expect(step(gap)).toStrictEqual({ as: "finish", build: "web" })
  })

  test("what only an administrator can change has no button", () => {
    const gap = listedGap({
      rule: "network-policy-not-enforced",
      fix: { type: "enforceNetworkPolicies" },
    })
    expect(step(gap)).toStrictEqual({ as: "none" })
  })

  test("several findings with a form each, or none, are for a person to decide", () => {
    const blocked = listedGap({
      rule: "blocked-connection",
      fix: {
        type: "allowConnection",
        from: "a",
        to: "b",
        workload: { kind: "Deployment", name: "b" },
      },
    })
    expect(step(blocked)).toMatchObject({ as: "open" })
    expect(step(blocked, blocked)).toStrictEqual({ as: "look" })
    expect(step(unsaved("db"))).toStrictEqual({ as: "look" })
  })
})

test("a row is skipped for each of its services once", () => {
  expect(skipChange(rowOf(unsaved("db"), unsaved("db"), unsaved("queue")), true)).toStrictEqual({
    op: "skipSuggestion",
    rule: "ephemeral-data",
    about: ["Deployment/db", "Deployment/queue"],
    skipped: true,
  })
})

test("a map node is marked for its own warnings that the page of suggestions lists", () => {
  const about = "Cluster/pg"
  const db = listedGap({ about })
  const gaps = [
    db,
    listedGap({ about, severity: "advice" }),
    listedGap({ about, skipped: true }),
    listedGap({ about, group: "broken" }),
    listedGap({ about: "Cluster/other" }),
  ]
  expect(warningsAbout(gaps, { kind: "Cluster", name: "pg" })).toStrictEqual([db])
})
