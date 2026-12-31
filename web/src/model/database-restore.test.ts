import { describe, expect, test } from "bun:test"

import type { Target } from "@/model/connect"
import {
  inputInstants,
  inputTime,
  timeOfInput,
  pointInTime,
  pointServices,
  recoveryRange,
  restoredName,
  restoreKin,
  restorePoints,
} from "@/model/database-restore"
import type { Database } from "@/model/databases"
import { insideRange } from "@/model/restore-form"
import type { Service } from "@/model/service"

const run = (name: string, restoreFrom?: string, outcome = "succeeded") => ({
  name,
  provider: "x",
  outcome,
  restoreFrom,
  startedAt: "2026-10-22T03:01:00Z",
  targets: [],
})

const base = (patch: Partial<Database>): Database =>
  ({
    name: "shop",
    members: 1,
    storage: "5Gi",
    storageClass: "fast",
    pods: [],
    claims: [],
    state: "ready",
    connection: {
      host: "shop-rw.demo.svc",
      port: 5432,
      secretName: "shop-app",
      passwordKey: "password",
    },
    app: { username: "app", database: "app", secretName: "shop-app", passwordKey: "password" },
    backups: { schedules: [], runs: [], ready: true, standing: { state: "ok", health: "ok" } },
    ...patch,
  }) as Database

describe("restore points", () => {
  test("are the succeeded runs that name what to restore", () => {
    const pg = base({
      engine: "postgresql",
      backups: {
        schedules: [],
        ready: true,
        runs: [run("a", "id-a"), run("b", undefined), run("c", "id-c", "failed")],
        standing: { state: "ok", health: "ok", restorableTo: "2026-10-22T03:01:00Z" },
      } as Database["backups"],
    })
    expect(restorePoints(pg).map((p) => p.backup)).toEqual(["a"])
  })

  test("there are none once the server says nothing can be restored", () => {
    const gone = base({
      backups: {
        schedules: [],
        ready: false,
        runs: [run("a", "id-a")],
        standing: { state: "off", health: "warn" },
      } as Database["backups"],
    })
    expect(restorePoints(gone)).toEqual([])
  })

  test("a restore can use either side of an archive break but not the unarchived seconds", () => {
    const pg = base({
      backups: {
        ...base({}).backups,
        standing: {
          state: "ok",
          health: "ok",
          anyTime: true,
          anyTimeFrom: "2026-10-20T03:00:00Z",
          restorableTo: "2026-10-25T11:55:00Z",
          beforeBreakTo: "2026-10-21T09:55:00Z",
          archiveBreak: {
            reason: "primaryChanged",
            at: "2026-10-21T10:00:00Z",
            completeFrom: "2026-10-22T03:05:00Z",
          },
        },
      },
    })
    const accepts = (at: string) => insideRange(new Date(at), recoveryRange(pg))
    expect(accepts("2026-10-21T09:55:00Z")).toBe(true)
    expect(accepts("2026-10-21T09:55:01Z")).toBe(false)
    expect(accepts("2026-10-21T10:00:00Z")).toBe(false)
    expect(accepts("2026-10-22T03:05:00Z")).toBe(true)
  })

  test("a restore goes back as far as the person asks when nothing says where the backups begin", () => {
    const standing = {
      state: "ok",
      health: "ok",
      anyTime: true,
      restorableTo: "2026-10-26T03:00:02Z",
    } as const
    const accepts = (at: string, patch: Partial<Database["backups"]["standing"]> = {}) => {
      const backups = { ...base({}).backups, standing: { ...standing, ...patch } }
      return insideRange(new Date(at), recoveryRange(base({ backups })))
    }
    expect(accepts("2020-01-01T00:00:00Z")).toBe(true)
    expect(accepts("2026-10-26T03:00:02Z")).toBe(true)
    expect(accepts("2026-10-26T03:00:03Z")).toBe(false)

    const moved = {
      beforeBreakTo: "2026-10-24T03:00:41Z",
      archiveBreak: {
        reason: "newPlace",
        at: "2026-10-24T03:00:41Z",
        completeFrom: "2026-10-25T03:00:41Z",
      },
    } as const
    expect(accepts("2020-01-01T00:00:00Z", moved)).toBe(true)
    expect(accepts("2026-10-24T12:00:00Z", moved)).toBe(false)
    expect(accepts("2026-10-25T03:00:41Z", moved)).toBe(true)
  })

  test("a database that archives its log restores to any second of its range, typed in the shown zone", () => {
    const pg = base({
      backups: {
        ...base({}).backups,
        standing: {
          state: "ok",
          health: "ok",
          anyTime: true,
          anyTimeFrom: "2026-10-20T03:00:00Z",
          restorableTo: "2026-10-25T11:55:00Z",
        },
      },
    })
    expect(recoveryRange(pg)).toEqual({
      from: new Date("2026-10-20T03:00:00Z"),
      to: new Date("2026-10-25T11:55:00Z"),
    })
    const typed = new Date("2026-10-24T07:30:05Z")
    expect(inputTime(typed, true)).toBe("2026-10-24T07:30:05")
    for (const utc of [true, false]) expect(timeOfInput(inputTime(typed, utc), utc)).toEqual(typed)
    expect(timeOfInput("", true)).toBeUndefined()
    expect(pointInTime(new Date("2026-10-24T07:30:05.123Z")).target).toBe("2026-10-24T07:30:05Z")
  })

  test("editing either New York occurrence keeps its instant and rejects skipped times", () => {
    const zone = process.env.TZ
    try {
      process.env.TZ = "America/New_York"
      for (const hour of ["05", "06"]) {
        const time = new Date(`2026-11-01T${hour}:30:00Z`)
        expect(timeOfInput(inputTime(time, false), false, time)).toEqual(time)
      }
      const range = { from: new Date("2026-11-01T06:00Z"), to: new Date("2026-11-01T06:30Z") }
      const valid = inputInstants("2026-11-01T01:30", false).filter((at) => insideRange(at, range))
      expect(valid.map((at) => pointInTime(at).target)).toEqual(["2026-11-01T06:30:00Z"])
      expect(timeOfInput("2026-03-08T02:30", false)).toBeUndefined()
      process.env.TZ = "Asia/Taipei"
      expect(timeOfInput("2026-11-01T01:30", false)).toEqual(new Date("2026-10-31T17:30Z"))
    } finally {
      process.env.TZ = zone
    }
  })

  test("the new name is the original's with the date, cut to fit", () => {
    const now = new Date(2026, 9, 3)
    expect(restoredName("shop", now)).toBe("shop-restored-1003")
    expect(restoredName("a-very-long-database-name", now)).toBe("a-very-long-data-restored-1003")
  })
})

describe("moving services between the original and the restored database", () => {
  type Env = Service["containers"][number]["env"][number]
  const literal = (name: string, value: string) =>
    ({ name, value, source: { kind: "Literal" } }) as Env
  const fromSecret = (name: string, secret: string, key: string) =>
    ({ name, source: { kind: "Secret", name: secret, key } }) as Env
  const target = (name: string, env: Env[]): Target => ({
    kind: "Deployment",
    name,
    containers: [{ name, env }] as Target["containers"],
  })

  const mongo = (name: string, secret: string) =>
    base({
      engine: "mongodb",
      name,
      connection: {
        host: `${name}-rs0.demo.svc`,
        port: 27017,
        secretName: `${name}-secrets`,
        passwordKey: "p",
      },
      app: { username: "app", database: "app", secretName: secret, passwordKey: "app" },
    })

  test("a Secret variable reads the copy's Secret, and a URL its host; others are left alone", () => {
    const from = mongo("shop", "shop-custom-user-secret")
    const to = mongo("copy", "copy-custom-user-secret")
    const api = target("api", [
      fromSecret("MONGOPASSWORD", "shop-custom-user-secret", "app"),
      literal("MONGO_URL", "mongodb://app:$(MONGOPASSWORD)@shop-rs0.demo.svc:27017/app"),
      literal("PORT", "8080"),
    ])
    expect(pointServices(from, to, [api, target("idle", [literal("X", "y")])])).toEqual([
      {
        op: "env",
        workload: { kind: "Deployment", name: "api" },
        changes: [
          {
            op: "set",
            name: "MONGOPASSWORD",
            valueFrom: { secretKeyRef: { name: "copy-custom-user-secret", key: "app" } },
          },
          {
            op: "set",
            name: "MONGO_URL",
            value: "mongodb://app:$(MONGOPASSWORD)@copy-rs0.demo.svc:27017/app",
          },
        ],
      },
    ])
  })

  test("the copy knows its source, and the source its copies", () => {
    const shop = mongo("shop", "a")
    const copy = { ...mongo("copy", "b"), restored: { from: "shop", stage: "restored" as const } }
    expect(restoreKin(copy, [shop, copy]).source).toBe(shop)
    expect(restoreKin(shop, [shop, copy]).copies).toEqual([copy])
  })
})
