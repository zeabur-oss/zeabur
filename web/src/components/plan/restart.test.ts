import { expect, test } from "bun:test"
import type { Schemas } from "@/api/client"
import { restartAll, uninterrupted } from "@/components/plan/restart"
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
  expect(text).toContain("one at a time for web")
  expect(text).toMatch(/agent.*delet/i)
  expect(text).toContain("daily Runs on schedule")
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
