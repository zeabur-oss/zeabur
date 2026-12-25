import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Database } from "@/model/databases"
import { backupRows, outages, unlisted } from "@/model/project-backups"
import type { ProjectDisk } from "@/model/project-disks"

const AT = "2026-10-26T02:00:00Z"

/** Only the fields the rows read. */
const database = (name: string, standing: Schemas.DatabaseBackupStanding): Database => {
  const found: unknown = {
    name,
    engine: "postgresql",
    provider: "cloudnative-pg",
    backupAbilities: { onDemand: true, anyTime: true, keeps: "days", folder: true },
    claims: [],
    backups: {
      ready: true,
      runs: [],
      schedules: [{ name: "daily", cron: "0 0 2 * * *", paused: false }],
      standing,
      store: { name: "s", secretName: `${name}-s3`, inUse: true },
    },
  }
  return found as Database
}

const disk = (claim: string): ProjectDisk => ({
  key: claim,
  kind: "unused",
  disk: { claims: [claim], unlimited: false },
})

const data = (coverage: Partial<Schemas.BackupCoverage>[] = []): Schemas.ProjectBackups => ({
  coverage: coverage.map((c) => ({
    target: { kind: "volume", name: "files" },
    state: "unscheduled",
    health: "warn",
    scheduledBy: [],
    inProject: false,
    points: [],
    backedUp: false,
    errors: [],
    ...c,
  })),
  unscheduled: [],
  schedules: [],
  providers: [{ module: "k8up", component: null }],
  keysFrom: { "orders-s3": "r2", "users-s3": "r2" },
  errors: [],
})

const rowsOf = (source: Partial<Parameters<typeof backupRows>[0]>) =>
  backupRows({ data: data(), databases: [], disks: [], startable: () => true, ...source })

describe("backupRows", () => {
  test("a disk whose backups were not read is not one without a backup", () => {
    const [unread] = rowsOf({
      data: data([{ state: "unknown" }]),
      disks: [disk("files")],
    })
    expect(unread).toMatchObject({ standing: "unknown", offer: undefined })
    const [missing] = rowsOf({ data: undefined, disks: [disk("files")] })
    expect(missing).toMatchObject({ standing: "unknown", offer: undefined })
  })

  test("restore is offered only for a finished backup", () => {
    const [none] = rowsOf({ data: data([{}]), disks: [disk("files")] })
    expect(none).toMatchObject({ standing: "none", offer: "setUp" })
    const [done] = rowsOf({ data: data([{ restorableTo: AT }]), disks: [disk("files")] })
    expect(done).toMatchObject({ standing: "restorable", offer: "restore" })
    const [waiting] = rowsOf({
      databases: [database("orders", { state: "waiting", health: "progress" })],
    })
    expect(waiting).toMatchObject({ standing: "waiting", offer: "now" })
  })
})

test("backups failing to one place are one cause, and one alone stays on its row", () => {
  const failing = { state: "failing", health: "warn", failingSince: AT } as const
  const rows = rowsOf({
    databases: [database("orders", failing), database("users", failing)],
  })
  expect(outages(rows)).toEqual([expect.objectContaining({ location: "r2", since: AT })])
  expect(outages(rows.slice(1))).toEqual([])
})

test("a failing target with a row of its own is not named again", () => {
  const { coverage } = data([
    { target: { kind: "database", name: "orders", engine: "postgresql" } },
    { target: { kind: "volume", name: "files" } },
    { target: { kind: "namespace", name: "shop" } },
  ])
  const rows = rowsOf({
    databases: [database("orders", { state: "failing", health: "warn" })],
    disks: [disk("files")],
  })
  expect(unlisted(coverage, rows).map((c) => c.target.name)).toEqual(["shop"])
})
