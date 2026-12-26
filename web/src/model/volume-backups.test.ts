import { describe, expect, test } from "bun:test"

import {
  lastBackupOf,
  swapToVolume,
  backupUser,
  newVolumeTarget,
  ownSchedule,
  scheduleOf,
  volumeBackupForm,
  volumeTargetProblems,
} from "@/model/volume-backups"
import type { Schemas } from "@/api/client"
import { backupSchedule } from "@/test/fixtures"

const target = {
  ...newVolumeTarget(),
  endpoint: "https://s3.test/",
  bucket: "backups",
  accessKey: "id",
  secretKey: "key",
  region: "eu",
}

describe("volume backups", () => {
  test("keys come typed, or from an S3 destination by name", () => {
    expect(volumeBackupForm(target, { type: "root" })).toMatchObject({
      keys: { type: "typed", accessKey: "id", secretKey: "key" },
      keepDays: 7,
      keepLast: 3,
      keepWeekly: 4,
      as: { type: "root" },
    })
    expect(volumeBackupForm({ ...target, destination: "r2" }, { type: "root" }).keys).toEqual({
      type: "destination",
      name: "r2",
    })
  })

  test("backups run as the service's user, and as root only when the service may", () => {
    expect(backupUser({ runAs: { user: 1000, fsGroup: 1000, nonRoot: true } })).toEqual({
      type: "user",
      user: 1000,
      fsGroup: 1000,
    })
    expect(backupUser({ runAs: { nonRoot: true } })).toEqual({ type: "user" })
    expect(backupUser({})).toEqual({ type: "root" })
    expect(backupUser({ runAs: { user: 0 } })).toEqual({ type: "root" })
  })

  test("retention counts are whole and bounded", () => {
    expect(volumeTargetProblems(target)).toEqual([])
    expect(volumeTargetProblems({ ...target, keepLast: -1 })).toEqual(["keep"])
    expect(volumeTargetProblems({ ...target, keepWeekly: 1.5 })).toEqual(["keep"])
  })

  test("a claim's schedule is the one made for it, else one that covers it", () => {
    const shared = backupSchedule({
      name: "shop/every",
      provider: "k8up",
      targets: [{ kind: "volume", name: "uploads" }],
    })
    const own = backupSchedule({
      name: "shop/nightly",
      provider: "k8up",
      targets: [{ kind: "volume", name: "uploads" }],
      onlyVolume: "uploads",
    })
    expect(scheduleOf({ schedules: [shared, own] }, "uploads")).toBe(own)
    expect(scheduleOf({ schedules: [shared] }, "uploads")).toBe(shared)
    expect(scheduleOf({ schedules: [shared, own] }, "cache")).toBeUndefined()
  })

  test("only a schedule that backs up nothing else can be stopped from the disk", () => {
    const every = backupSchedule({
      name: "shop/uploads-backup",
      provider: "k8up",
      targets: [{ kind: "volume", name: "uploads" }],
    })
    expect(ownSchedule(every, "uploads")).toBe(false)
    expect(ownSchedule({ ...every, onlyVolume: "uploads" }, "uploads")).toBe(true)
  })
})

describe("restoring a volume from a backup point", () => {
  test("the service switches claims in one change", () => {
    expect(swapToVolume({ kind: "Deployment", name: "web" }, "data", "data-restored-1025")).toEqual(
      [
        {
          op: "swapClaim",
          workload: { kind: "Deployment", name: "web" },
          from: "data",
          to: "data-restored-1025",
        },
      ],
    )
  })
})

describe("the last backup a deletion speaks of", () => {
  const run = (outcome: Schemas.BackupRun["outcome"]): Schemas.BackupRun => ({
    name: "b",
    provider: "k8up",
    outcome,
    finishedAt: "2026-10-26T02:00:00Z",
    targets: [],
  })
  const refused: Schemas.Status = { code: 403, message: "", reason: "Forbidden" }
  const last = (own: Partial<Schemas.BackupCoverage>, errors: Schemas.Status[] = []) =>
    lastBackupOf(
      {
        coverage: [
          {
            target: { kind: "volume", name: "data" },
            state: "unscheduled",
            scheduledBy: [],
            points: [],
            backedUp: false,
            errors: [],
            ...own,
          },
        ],
        unscheduled: [],
        schedules: [],
        providers: [],
        keysFrom: {},
        errors,
      },
      "data",
    )

  test("is a stored one, else the last run that succeeded", () => {
    const at = "2026-10-26T02:00:00Z"
    expect(last({ restorableTo: at })).toEqual({ said: "lastBackup", at })
    expect(last({ points: [run("failed"), run("succeeded")] })).toEqual({ said: "lastRun", at })
  })

  test("is none only when every read that could show one was complete", () => {
    expect(last({})).toEqual({ said: "noBackup" })
    const ofDatabases = { ...refused, details: { group: "postgresql.cnpg.io", kind: "backups" } }
    expect(last({}, [ofDatabases])).toEqual({ said: "noBackup" })
    for (const unknown of [
      last({}, [refused]),
      last({ state: "unknown" }),
      last({ backedUp: true, points: [run("partiallyFailed")] }),
      lastBackupOf(undefined, "data"),
    ])
      expect(unknown).toEqual({ said: "backupUnknown" })
  })
})
