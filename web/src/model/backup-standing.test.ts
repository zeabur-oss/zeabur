import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { backupStanding, backupTrouble } from "@/model/backup-standing"
import { database, echoT as t } from "@/test/fixtures"

const words = (standing: Schemas.DatabaseBackupStanding, ready = true) =>
  backupStanding(t, database({ backups: { ready, runs: [], schedules: [], standing } }), (at) => at)

describe("how backups stand", () => {
  test("backups that could not be read never read as no backup", () => {
    expect(words({ state: "unknown", health: "idle" })).toEqual({
      tone: "idle",
      headline: "dbBackups.unknown",
      outlook: "dbBackups.unread",
    })
  })

  test("a missing run result does not repeat the headline", () => {
    const db = database({
      backups: {
        ready: true,
        schedules: [],
        runs: [{ name: "nightly", provider: "S3", targets: [], outcome: "unknown" }],
        standing: { state: "unknown", health: "idle" },
      },
    })
    const { headline, outlook } = backupStanding(t, db, (at) => at)
    expect(outlook).not.toBe(headline)
  })

  test("backups that fail still say how far back the data can come", () => {
    expect(words({ state: "failing", health: "warn", restorableTo: "monday" })).toEqual({
      tone: "warn",
      headline: "dbBackups.restorableTo(monday)",
      outlook: "dbBackups.failing",
    })
  })

  test("backups turned off keep what they had, and without any the data is not recoverable", () => {
    expect(words({ state: "off", health: "warn", restorableTo: "monday" })).toMatchObject({
      headline: "dbBackups.restorableTo(monday)",
      outlook: "dbBackups.off",
    })
    expect(words({ state: "off", health: "warn" })).toMatchObject({
      headline: "backups.none",
      outlook: "dbBackups.offNone",
    })
  })
})

describe("the trouble with the last backup", () => {
  const run = (over: Partial<Schemas.BackupRun>): Schemas.BackupRun => ({
    name: "nightly",
    provider: "S3",
    targets: [],
    outcome: "succeeded",
    startedAt: "monday",
    finishedAt: "tuesday",
    ...over,
  })
  const of = (runs: Schemas.BackupRun[], stalled: string[] = []) =>
    backupTrouble(
      database({
        backups: {
          ready: true,
          runs,
          schedules: [],
          standing: { state: "ok", health: "ok", stalled },
        },
      }),
    )

  test("a recent success does not hide the schedule that stopped", () => {
    const db = database({
      backups: {
        ready: true,
        schedules: [],
        runs: [run({})],
        standing: {
          state: "failing",
          health: "warn",
          missedSchedule: "daily",
          failingSince: "sunday",
        },
      },
    })
    expect(backupTrouble(db)).toEqual({ as: "standing" })
    expect(backupStanding(t, db, (at) => at).outlook).toBe("dbBackups.missedSince(daily, sunday)")
  })

  test("a recent success does not hide the log archive that fails", () => {
    const db = database({
      backups: {
        ready: true,
        schedules: [],
        runs: [run({})],
        standing: { state: "failing", health: "warn", restorableTo: "monday" },
      },
    })
    expect(backupTrouble(db)).toEqual({ as: "standing" })
    expect(backupStanding(t, db, (at) => at).outlook).toBe("dbBackups.failing")
  })

  test("a good backup alone cannot confirm that schedules still run", () => {
    const db = database({
      backups: {
        ready: true,
        schedules: [],
        runs: [run({})],
        standing: { state: "unknown", health: "idle", restorableTo: "monday" },
      },
    })
    expect(backupTrouble(db)).toEqual({ as: "standing" })
    expect(backupStanding(t, db, (at) => at).outlook).toBe("dbBackups.scheduleUnknown")
  })

  test("is one that did not finish, since its start", () => {
    const going = run({ outcome: "running", finishedAt: undefined })
    expect(of([going], ["nightly"])).toEqual({ as: "unfinished", at: "monday" })
    expect(of([going])).toBeUndefined()
  })

  test("is one that failed, but not one before a good one", () => {
    const failed = run({ name: "failed", outcome: "failed" })
    expect(of([failed, run({})])).toEqual({ as: "failed", at: "tuesday" })
    expect(of([run({}), failed])).toBeUndefined()
  })
})
