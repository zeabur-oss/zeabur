import { expect, test } from "bun:test"
import type { Schemas } from "@/api/client"
import { restartAll, uninterrupted } from "@/components/plan/restart"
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

test("the review names each outcome and leaves jobs and paused services out of the write", () => {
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
    true,
  )
  expect(ask.changes).toEqual(
    [web, db, agent].map(({ kind, name }) => ({ op: "restart", workload: { kind, name } })),
  )
  const rows = ask.summary?.rows
  if (typeof rows !== "function") throw new Error("Missing restart review")
  const text = rows(preview(roll(web), roll(db, true, "Recreate"), roll(agent, false, "OnDelete")))
    .map((r) => [r.title, r.hint].join(" "))
    .join("\n")
  expect(ask.title).toBe("Restart 3 services")
  expect(text).toMatch(/^db may be down.*All replicas stop/)
  expect(text).toContain("web will replace replicas one at a time")
  expect(text).toMatch(/agent.*delet/i)
  expect(text).toContain("daily won't restart It still runs on schedule")
  expect(text).toContain("once Runs once")
  expect(text).toContain("idle Paused")
})

test("only an uninterrupted single restart can go ahead", () => {
  const ask = restartAll(t, [web], true)
  expect(uninterrupted(ask, { risk, preview: preview(roll(web)) })).toBe(true)
  expect(uninterrupted(ask, { risk, preview: preview(roll(web, true)) })).toBe(false)
  expect(uninterrupted(ask, { risk, preview: preview(roll(db)) })).toBe(false)
  expect(uninterrupted(ask, { risk, preview: preview() })).toBe(false)
  expect(
    uninterrupted(ask, { risk: { level: "high", reasons: [] }, preview: preview(roll(web)) }),
  ).toBe(false)
  const mixed = restartAll(t, [web, service({ kind: "CronJob" })], true)
  expect(uninterrupted(mixed, { risk, preview: preview(roll(web)) })).toBe(false)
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
    { title: "db may be down for a short time" },
    { title: "a and b may be down for a short time" },
  ])
  expect(scratchRows(t, [loss("a"), loss("b")])).toEqual([
    { title: "Temporary files of a and b are emptied", hint: "Files in /tmp aren't kept." },
  ])
})
