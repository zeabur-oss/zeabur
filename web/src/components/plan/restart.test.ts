import { expect, test } from "bun:test"
import type { Schemas } from "@/api/client"
import { restartIntro, restartAll, uninterrupted } from "@/components/plan/restart"
import { replaceEffects, scratchRows } from "@/model/replace-effects"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { service } from "@/test/fixtures"

const t = translator(en)
const web = service()
const db = service({ kind: "StatefulSet", name: "db" })
const agent = service({ kind: "DaemonSet", name: "agent" })
const roll = (
  workload: Schemas.WorkloadRef,
  downtime = false,
  strategy = "RollingUpdate",
): Schemas.Rollout => ({ workload, downtime, strategy, actions: ["roll"] })
const preview = (...rollouts: Schemas.Rollout[]): Schemas.Preview => ({
  rollouts,
  domains: [],
  dataLoss: [],
  databases: [],
  deletedDatabases: [],
  removals: [],
})
const risk: Schemas.Risk = { level: "low", reasons: [] }

test("the review leaves jobs and services without replicas out of the write", () => {
  const rollouts = [roll(web), roll(db, true, "Recreate"), roll(agent, false, "OnDelete")]
  const ask = restartAll(
    t,
    [
      web,
      db,
      agent,
      service({ kind: "Job", name: "once" }),
      service({ kind: "CronJob", name: "daily" }),
      service({ name: "idle", replicas: { desired: 0, ready: 0 } }),
    ],
    {
      preview: preview(...rollouts, { ...roll({ kind: "Deployment", name: "idle" }), replicas: 0 }),
      objects: [],
      risk,
      impact: [],
      warnings: [],
    },
  )
  expect(ask.changes).toEqual(
    [web, db, agent].map(({ kind, name }) => ({ op: "restart", workload: { kind, name } })),
  )
  const text = [...replaceEffects(t, rollouts), ...ask.skipped]
    .map((r) => [r.title, "hint" in r ? r.hint : ""].join(" "))
    .join("\n")
  expect(text).toMatch(/^db will stop all replicas first/)
  expect(text).toContain("web will replace replicas in batches")
  expect(text).not.toContain("Connections keep working")
  expect(text).toMatch(/agent.*delet/i)
  expect(text).toContain("daily won't restart It still runs on schedule")
  expect(text).toContain("once won't restart Runs once")
  expect(text).toContain("idle won't restart Set to 0 replicas")
})

test("only an uninterrupted single restart can go ahead", () => {
  expect(uninterrupted(web, { risk, preview: preview(roll(web)) })).toBe(true)
  expect(uninterrupted(web, { risk, preview: preview(roll(web, true)) })).toBe(false)
  expect(uninterrupted(web, { risk, preview: preview(roll(db)) })).toBe(false)
  expect(uninterrupted(web, { risk, preview: preview() })).toBe(false)
  expect(
    uninterrupted(web, { risk: { level: "high", reasons: [] }, preview: preview(roll(web)) }),
  ).toBe(false)
  expect(uninterrupted(db, { risk, preview: preview(roll(db, false, "OnDelete")) })).toBe(false)
  expect(uninterrupted(web, { risk, preview: preview(roll(web), roll(db)) })).toBe(false)
})

test("services that stop for the same reason share a row, and scratch space has its own", () => {
  const one = (name: string) => ({
    ...roll({ kind: "Deployment", name }, true),
    replicas: 1,
  })
  const loss = (name: string): Schemas.DataLoss => ({
    kind: "emptyDir",
    workload: { kind: "Deployment", name },
    volume: "tmp",
    mountPaths: ["/tmp"],
  })
  expect(replaceEffects(t, [one("a"), one("b"), roll(db, true, "Recreate")])).toMatchObject([
    { title: expect.stringContaining("a and b will be offline while") },
    { title: expect.stringContaining("db will stop all replicas first") },
  ])
  expect(scratchRows(t, [loss("a"), loss("b")])).toEqual([
    { title: "Temporary files of a and b will be deleted", hint: "Files in /tmp aren't kept." },
  ])
})

test("one replica can stay ready during a surge, but a StatefulSet replaces it in place", () => {
  const single = { ...roll(web), replicas: 1 }
  expect(replaceEffects(t, [single])[0]?.title).toContain("keep at least one running")
  expect(replaceEffects(t, [{ ...roll(db, true), replicas: 1 }])[0]?.title).toContain("offline")
  expect(replaceEffects(t, [roll(agent, true)])[0]?.title).toContain("on each server")
  expect(replaceEffects(t, [{ ...single, downtime: true }])[0]?.title).toContain("only replica")
})

test("an incomplete server scan names only services whose placement is missing", () => {
  const local = { ...web, namespace: "shop", canChange: true, canReadLogs: true, elsewhere: false }
  const other = { ...local, name: "db", elsewhere: true }
  const notRead = { ...local, name: "app", elsewhere: null }
  const intro = restartIntro(t, [local, other, notRead])
  expect(intro).toContain("shop/db")
  expect(intro).toContain("shop/app")
  expect(intro).not.toContain("shop/web")
})
