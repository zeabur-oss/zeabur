import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  chosenPoint,
  causeOf,
  historyOf,
  nextStep,
  projectRows,
  rowsOfBackup,
} from "@/model/cluster-backup-page"

const project = (name: string, patch: Partial<Schemas.BackupProject> = {}) =>
  ({
    project: name,
    restorableTo: "2026-10-25T03:00:00Z",
    points: [],
    scheduled: true,
    data: [],
    targets: [],
    errors: [],
    ...patch,
  }) satisfies Schemas.BackupProject

const data = (
  state: Schemas.ClusterBackups["verdict"]["state"],
  patch: Partial<Schemas.ClusterBackups> = {},
): Schemas.ClusterBackups => ({
  verdict: { state, health: "ok" },
  namespace: "velero",
  serverAvailable: true,
  notice: { state: "nobody", channels: [] },
  locations: { items: [] },
  schedules: { items: [] },
  backups: { items: [] },
  unread: [],
  restores: { items: [] },
  errors: [],
  providers: [],
  totalBackups: 0,
  canChange: { allowed: true, denied: false },
  canRestore: { allowed: true, denied: false },
  ...patch,
})

const failing = {
  target: { kind: "database", name: "orders" },
  state: "failing",
  scheduledBy: [],
  points: [],
  backedUp: false,
  errors: [],
} satisfies Schemas.BackupCoverage

describe("a project's row", () => {
  test("names the data no finished backup holds, not the data that could not be read", () => {
    const [row] = projectRows(
      [
        project("shop", {
          data: [
            { target: { kind: "volume", name: "cache" }, state: "unscheduled", backedUp: false },
            { target: { kind: "volume", name: "data" }, state: "failing", backedUp: true },
            { target: { kind: "volume", name: "odd" }, state: "unknown", backedUp: false },
          ],
        }),
      ],
      [],
    )
    expect(row?.missing).toEqual(["cache"])
    expect(row?.unread).toBe(true)
  })

  test("a project that a restore brought back is listed once, as a live one", () => {
    const rows = projectRows([project("wiki")], [{ project: "wiki", points: [] }])
    expect(rows.map((r) => [r.project, r.deleted])).toEqual([["wiki", false]])
  })

  test("a deleted project goes as far back as its newest complete backup", () => {
    const point = (backup: string, partial: boolean) => ({
      backup,
      partial,
      at: `2026-10-2${backup}T03:00:00Z`,
      fsBackup: true,
    })
    const [row] = projectRows(
      [],
      [{ project: "blog", points: [point("5", true), point("4", false)] }],
    )
    expect(row?.restorableTo).toBe("2026-10-24T03:00:00Z")
  })
})

describe("the first line", () => {
  test("a location at fault is the cause, with every project it stops", () => {
    const cause = causeOf(
      data("locationUnavailable", {
        keysFrom: "r2-backups",
        locations: {
          items: [
            {
              name: "default",
              namespace: "velero",
              default: true,
              provider: "aws",
              bucket: "backups",
              state: "failing",
              phase: "Unavailable",
              problem: "accessDenied",
            },
          ],
        },
      }),
      projectRows([project("shop"), project("tools")], []),
      true,
    )
    expect(cause).toMatchObject({
      kind: "location",
      location: { name: "r2-backups", problem: "accessDenied" },
      affected: 2,
    })
  })

  test("a schedule that makes no backups comes before the good backups it made earlier", () => {
    const rows = projectRows([project("shop")], [])
    const said = (verdict: Partial<Schemas.BackupVerdict>) => {
      const found = data("ok")
      return causeOf({ ...found, verdict: { ...found.verdict, ...verdict } }, rows, true)
    }
    const since = "2026-10-22T03:00:00Z"
    expect(said({ state: "missed", schedule: "zeabur", since })).toMatchObject({
      kind: "missed",
      tone: "fail",
      since,
      affected: 1,
    })
    expect(said({ state: "scheduleRefused", schedule: "zeabur" })).toMatchObject({
      kind: "scheduleRefused",
      tone: "fail",
    })
    expect(said({ state: "unknown", schedule: "every-day" })).toMatchObject({
      kind: "timesUnknown",
      tone: "idle",
    })
  })

  test("good backups of the cluster do not hide a project whose own backups fail", () => {
    const rows = projectRows([project("shop", { targets: [failing] }), project("tools")], [])
    expect(causeOf(data("ok"), rows, true)).toMatchObject({ kind: "data", projects: ["shop"] })
  })

  test("a newer backup of another project does not hide a project whose last backup failed", () => {
    const whole = { ...failing, target: { kind: "namespace", name: "shop" } } as const
    const rows = projectRows([project("shop", { targets: [whole] }), project("tools")], [])
    expect(causeOf(data("ok"), rows, true)).toMatchObject({ kind: "data", projects: ["shop"] })
  })

  test("a schedule set up elsewhere is neither resumed nor run now from here", () => {
    const paused = data("paused")
    expect(nextStep(paused, causeOf(paused, [], true))).toBe("addSchedule")
    const good = data("ok")
    expect(nextStep(good, causeOf(good, [], true))).toBeUndefined()
  })

  test("backups that need another key are not all well, and Velero takes the key", () => {
    const unread = (otherKey: boolean) =>
      data("unread", {
        unread: [{ name: "zeabur-1", location: "default", otherKey, reason: "StatusCode: 403" }],
      })
    for (const cause of [causeOf(unread(true), [], true), causeOf(data("ok"), [], true, true)]) {
      expect(cause).toMatchObject({ kind: "unread", tone: "warn", otherKey: true })
      expect(nextStep(unread(true), cause)).toBe("openVelero")
    }
    const other = causeOf(unread(false), [], true)
    expect(other).toMatchObject({ kind: "unread", otherKey: false })
    expect(nextStep(unread(false), other)).toBeUndefined()
    expect(causeOf(data("failed"), [], true, true).kind).toBe("failed")
    const rows = projectRows([project("shop", { targets: [failing] })], [])
    expect(causeOf(unread(true), rows, true).kind).toBe("data")
  })

  test("a project without data whose schedule could not be read is not called safe", () => {
    const whole = {
      ...failing,
      target: { kind: "namespace", name: "shop" },
      state: "unknown",
    } as const
    expect(
      causeOf(data("ok"), projectRows([project("shop", { targets: [whole] })], []), true).kind,
    ).toBe("unknown")
  })

  test("a project that could not be read is not called safe", () => {
    const rows = projectRows(
      [project("shop", { errors: [{ message: "refused", code: 403, reason: "Forbidden" }] })],
      [],
    )
    expect(causeOf(data("ok"), rows, true).kind).toBe("unknown")
  })
})

describe("while the projects are not known", () => {
  test.each([
    ["loading or failed, with none read", []],
    ["failed, with an earlier list", projectRows([project("shop")], [])],
  ])("good backups are not called good: %s", (_, rows) => {
    expect(causeOf(data("ok"), rows, false).kind).toBe("unknown")
    expect(causeOf(data("running"), rows, false).kind).toBe("unknown")
  })

  test("a project partly read is not covered by the others", () => {
    const refused = { message: "refused", code: 403, reason: "Forbidden" }
    const rows = projectRows([project("shop", { errors: [refused] }), project("tools")], [])
    expect(causeOf(data("ok"), rows, true).kind).toBe("unknown")
  })

  test("what is known to stop backups is still said", () => {
    expect(causeOf(data("noSchedule"), [], false).kind).toBe("noSchedule")
  })
})

test("backups and restores are one history, newest first", () => {
  const object = { apiVersion: "velero.io/v1", kind: "Backup", namespace: "velero", name: "b" }
  const history = historyOf(
    data("ok", {
      backups: {
        items: [
          {
            name: "b",
            namespaces: [],
            excluded: [],
            fsBackup: true,
            outcome: "succeeded",
            startedAt: "2026-10-24T03:00:00Z",
            errors: 0,
            warnings: 0,
            object,
          },
        ],
      },
      restores: {
        items: [
          {
            name: "r",
            backup: "b",
            namespaces: ["shop"],
            outcome: "succeeded",
            startedAt: "2026-10-25T03:00:00Z",
            errors: 0,
            warnings: 0,
            object: { ...object, kind: "Restore", name: "r" },
          },
        ],
      },
    }),
  )
  expect(history.map((entry) => entry.type)).toEqual(["restore", "backup"])
})

test("a backup older than the times a project lists can still be restored", () => {
  const point = { backup: "old", at: "2026-09-01T03:00:00Z", partial: false, fsBackup: true }
  const rows = rowsOfBackup(projectRows([project("shop"), project("tools")], []), {
    point,
    live: ["shop"],
    deleted: ["wiki"],
  })
  expect(rows.map((r) => [r.project, r.deleted, r.points.map((p) => p.backup)])).toEqual([
    ["shop", false, ["old"]],
    ["wiki", true, ["old"]],
  ])
})

test("a restore never takes another backup for the chosen one that is gone", () => {
  const point = (backup: string) => ({
    backup,
    at: "2026-09-01T03:00:00Z",
    partial: false,
    fsBackup: true,
  })
  const points = [point("new"), point("old")]
  expect(chosenPoint(points, "old")?.backup).toBe("old")
  expect(chosenPoint(points, "deleted")).toBeUndefined()
  expect(chosenPoint(points, undefined)?.backup).toBe("new")
})
