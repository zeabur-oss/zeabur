import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Database } from "@/model/databases"
import {
  backupRows,
  failures,
  mayHaveStored,
  outages,
  withStored,
  type StoredRead,
} from "@/model/project-backups"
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
  kind: "other",
  disk: { claims: [claim], unlimited: false },
})

const data = (coverage: Partial<Schemas.BackupCoverage>[] = []): Schemas.ProjectBackups => ({
  coverage: coverage.map((c) => ({
    target: { kind: "volume", name: "files" },
    state: "unscheduled",
    scheduledBy: [],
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
  test("a schedule cannot prove that an older project backup took a disk", () => {
    const [scheduled] = rowsOf({
      data: data([
        { scheduledBy: ["velero:velero/daily"] },
        { target: { kind: "namespace", name: "shop" }, restorableTo: "2026-12-10T00:00:00Z" },
      ]),
      disks: [disk("files")],
    })
    expect(scheduled).toMatchObject({ projectCopy: false })
  })

  test("a disk whose backups were not read is not one without a backup", () => {
    const [unread] = rowsOf({
      data: data([{ state: "unknown" }]),
      disks: [disk("files")],
    })
    expect(unread).toMatchObject({ standing: "unknown", offers: [] })
    const [missing] = rowsOf({ data: undefined, disks: [disk("files")] })
    expect(missing).toMatchObject({ standing: "unknown", offers: [] })
  })

  test("restore is offered only for a finished backup", () => {
    const [none] = rowsOf({ data: data([{}]), disks: [disk("files")] })
    expect(none).toMatchObject({ standing: "none", offers: ["setUp"] })
    const [done] = rowsOf({ data: data([{ restorableTo: AT }]), disks: [disk("files")] })
    expect(done).toMatchObject({ standing: "restorable", offers: ["restore"] })
    const [waiting] = rowsOf({
      databases: [database("orders", { state: "waiting", health: "progress" })],
    })
    expect(waiting).toMatchObject({ standing: "waiting", offers: ["now"] })
  })
})

describe("withStored", () => {
  const read = (says: Partial<Schemas.VolumeRestores>): Schemas.VolumeRestores => ({
    snapshots: [],
    restores: [],
    errors: [],
    ...says,
  })
  const snapshot = (id: string, bucket: string, elsewhere?: boolean) => ({
    id,
    takenAt: AT,
    repository: `s3:https://s3.test/${bucket}`,
    elsewhere,
  })
  const rowWith = (stored: StoredRead) => {
    const [row] = rowsOf({ disks: [disk("files")], data: data([{}]) })
    if (!row || !mayHaveStored(row)) throw new Error("no disk without a time to restore to")
    return withStored(row, stored)
  }

  test("stopped backups are restored, and can be started again", () => {
    expect(rowWith(read({ snapshots: [snapshot("a", "now")] }))).toMatchObject({
      restorableTo: AT,
      stopped: true,
      offers: ["restore", "setUp"],
    })
  })

  test("a read that isn't there yet or failed doesn't say that there is no backup", () => {
    expect(rowWith("reading")).toMatchObject({ standing: "reading", offers: [] })
    expect(rowWith("unread")).toMatchObject({ standing: "unknown", offers: [] })
  })

  test("each earlier place is named once, with its backups", () => {
    const snapshots = [snapshot("a", "x", true), snapshot("b", "y", true), snapshot("c", "x", true)]
    const { stored, restorableTo } = rowWith(read({ schedule: "files-backup", snapshots }))
    expect(restorableTo).toBeUndefined()
    expect(stored?.earlier.map((e) => [e.place, e.snapshots.length])).toEqual([
      ["s3.test/x", 2],
      ["s3.test/y", 1],
    ])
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

test("what fails is named once: a database by its standing, a disk by its own schedule", () => {
  const standing = { state: "failing", health: "warn", failingSince: AT } as const
  const source = data([
    {
      target: { kind: "database", name: "orders", engine: "postgresql" },
      state: "ok",
      standing,
      store: { name: "s", secretName: "orders-s3", inUse: true },
    },
    {
      target: { kind: "database", name: "users", engine: "postgresql" },
      state: "failing",
      standing: { state: "off", health: "warn" },
    },
    { target: { kind: "volume", name: "files" }, state: "failing" },
    { target: { kind: "namespace", name: "shop" }, state: "failing" },
  ])
  const { rows, others } = failures(source, [disk("files")])
  expect(rows).toEqual([{ name: "orders", failing: true, failingSince: AT, location: "r2" }])
  expect(others.map((o) => o.coverage.target.kind)).toEqual(["volume", "namespace"])
})

test("a disk with the name of the project does not hide that the whole project's backup fails", () => {
  const volume = { kind: "volume", name: "shop" } as const
  const source = {
    ...data([
      { target: volume, state: "failing" },
      { target: { kind: "namespace", name: "shop" }, state: "failing" },
    ]),
    schedules: [
      { name: "shop/shop", provider: "k8up", cron: "0 2 * * *", paused: false, targets: [volume] },
    ],
  }
  const { rows, others } = failures(source, [disk("shop")])
  expect(rows).toMatchObject([{ claim: "shop", failing: true }])
  expect(others.map((o) => o.coverage.target.kind)).toEqual(["namespace"])
})
