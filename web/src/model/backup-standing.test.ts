import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { backupStanding } from "@/model/backup-standing"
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
