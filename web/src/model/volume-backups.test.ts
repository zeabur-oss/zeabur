import { describe, expect, test } from "bun:test"

import {
  swapToVolume,
  backUpVolumeNow,
  backupUser,
  newVolumeTarget,
  scheduleOf,
  volumeBackupForm,
  volumeTargetProblems,
} from "@/model/volume-backups"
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
    expect(backupUser({ runAs: { user: 1000, fsGroup: 1000 }, podSecurity: "restricted" })).toEqual(
      { type: "user", user: 1000, fsGroup: 1000 },
    )
    expect(backupUser({ podSecurity: "restricted" })).toEqual({ type: "user" })
    expect(backupUser({ podSecurity: "baseline" })).toEqual({ type: "root" })
    expect(backupUser({ runAs: { user: 0 }, podSecurity: "baseline" })).toEqual({ type: "root" })
  })

  test("retention counts are whole and bounded", () => {
    expect(volumeTargetProblems(target)).toEqual([])
    expect(volumeTargetProblems({ ...target, keepLast: -1 })).toEqual(["keep"])
    expect(volumeTargetProblems({ ...target, keepWeekly: 1.5 })).toEqual(["keep"])
  })

  test("backing up now names the schedule's one-off Backup", () => {
    const schedule = backupSchedule({
      name: "shop/uploads-backup",
      provider: "k8up",
      targets: [{ kind: "volume", name: "uploads" }],
      runNow: { apiVersion: "k8up.io/v1", kind: "Backup", spec: { tags: [] } },
    })
    const data = { schedules: [schedule] }
    expect(scheduleOf(data, "uploads")).toBe(schedule)
    expect(backUpVolumeNow(schedule, "uploads", new Date("2026-10-24T08:09:10Z"))).toEqual([
      {
        op: "create",
        object: {
          apiVersion: "k8up.io/v1",
          kind: "Backup",
          spec: { tags: [] },
          metadata: { name: "uploads-20261024-080910" },
        },
      },
    ])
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
