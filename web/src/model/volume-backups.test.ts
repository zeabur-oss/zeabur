import { describe, expect, test } from "bun:test"

import {
  swapToVolume,
  backupUser,
  newVolumeTarget,
  ownSchedule,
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
