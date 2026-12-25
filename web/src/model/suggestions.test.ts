import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { rowsOf, setAsk, skipChange, stepOf, warningsAbout } from "@/model/suggestions"
import { listedGap, project as projectOf, service } from "@/test/fixtures"

const t: Translate = (key, ..._args: unknown[]) => key

const project = projectOf({
  services: ["api", "worker", "report"].map((name) => service({ name })),
})

const limits = (name: string, memory = "256Mi", requests = "128Mi") =>
  listedGap({
    about: `Deployment/${name}`,
    service: `Deployment/${name}`,
    message: { key: "gap.resourceLimits.none", params: { missing: "limits.memory" } },
    fix: {
      type: "setResources",
      workload: { kind: "Deployment", name },
      values: { container: name, requests: { memory: requests }, limits: { memory } },
    },
  })

const rowOf = (...gaps: Schemas.ListedGap[]) => {
  const [row] = rowsOf(gaps, project)
  if (!row) throw new Error("no row")
  return row
}
const step = (...gaps: Schemas.ListedGap[]) => stepOf(rowOf(...gaps), project, t)

describe("rowsOf", () => {
  test("services with the same problem are one row", () => {
    const rows = rowsOf([limits("api"), limits("worker"), limits("report")], project)
    expect(rows).toMatchObject([
      { rule: "resource-limits", names: ["api", "worker", "report"], noun: "service" },
    ])
  })

  test("two containers of one service name it once", () => {
    expect(rowsOf([limits("api"), limits("api")], project)[0]?.names).toStrictEqual(["api"])
  })
})

describe("stepOf", () => {
  test("one confirmation sets every service, with the memory typed for each", () => {
    const set = step(limits("api"), limits("worker", "512Mi", "448Mi"), limits("report"))
    if (set.as !== "set") throw new Error(`sets the services, not ${set.as}`)
    const typed = ["768", "384"]
    const ask = setAsk(
      set.settings.slice(0, 2).map((setting, i) => ({ setting, mib: typed[i] })),
      "title",
      project,
      t,
    )
    expect(ask.changes).toMatchObject([
      { workload: { name: "api" }, requests: { memory: "128Mi" }, limits: { memory: "768Mi" } },
      // A limit under the reserved memory is refused, so the reserved memory follows it.
      { workload: { name: "worker" }, requests: { memory: "384Mi" }, limits: { memory: "384Mi" } },
    ])
  })

  test("a service whose value the server cannot choose is listed apart", () => {
    const check = (name: string, port?: number) =>
      listedGap({
        rule: "health-checks",
        service: `Deployment/${name}`,
        about: `Deployment/${name}`,
        fix: {
          type: "addReadinessCheck",
          workload: { kind: "Deployment", name },
          values: port ? { container: name, port, periodSeconds: 10 } : undefined,
        },
      })
    const set = step(check("api", 80), check("worker"))
    expect(set).toMatchObject({
      as: "set",
      settings: [{ gap: { about: "Deployment/api" } }],
      rest: [{ about: "Deployment/worker" }],
    })
    expect(step(check("worker"))).toMatchObject({ as: "open" })
  })

  test("several volumes without backups open the backups", () => {
    const volume = (claim: string) =>
      listedGap({ rule: "volume-without-backup", fix: { type: "backUpVolume", claim } })
    expect(step(volume("a"), volume("b"))).toStrictEqual({ as: "backups" })
  })

  test("what only an administrator can change has no button", () => {
    const gap = listedGap({
      rule: "network-policy-not-enforced",
      fix: { type: "enforceNetworkPolicies" },
    })
    expect(step(gap)).toStrictEqual({ as: "none" })
  })

  test("a person decides what the server cannot", () => {
    expect(step(listedGap({ rule: "pdb-headroom", fix: { type: "manual" } }))).toStrictEqual({
      as: "look",
    })
  })
})

test("a row is skipped for each of its services once", () => {
  expect(skipChange(rowOf(limits("api"), limits("api"), limits("worker")), true)).toStrictEqual({
    op: "skipSuggestion",
    rule: "resource-limits",
    about: ["Deployment/api", "Deployment/worker"],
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
