import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { en } from "@/i18n/en"
import type { StorageRow } from "@/model/database-parts"
import {
  backupsLine,
  changesLine,
  disksLine,
  domainsLine,
  optionalLine,
  suggestionsLine,
  unreadOf,
} from "@/model/project-summary"
import type { Domain } from "@/model/service"
import * as fx from "@/test/fixtures"

const t: Translate = (key, ...args) => {
  const message = en[key] as string | ((...a: unknown[]) => string)
  return typeof message === "function" ? message(...args) : message
}

const status = (code: number): Schemas.Status => ({ code, reason: "", message: "" })
const refused = "You don't have permission to read this"
const failed = "Couldn't read this"

test("a component that is not installed is not a failed read, and a refusal comes first", () => {
  expect(unreadOf([])).toBeUndefined()
  expect(unreadOf([status(404), null, undefined])).toBeUndefined()
  expect(unreadOf([status(500)])).toBe("failed")
  expect(unreadOf([status(500), status(403)])).toBe("refused")
})

describe("domains", () => {
  const domain = (https?: boolean) => ({ host: "a.example.com", https }) as Domain

  test("say how many, and how many have no HTTPS", () => {
    expect(domainsLine(t, [domain(true)])).toEqual({ text: "1 domain" })
    expect(domainsLine(t, [domain(true), domain(false), domain()])).toEqual({
      text: "3 domains, 1 without HTTPS",
      health: "warn",
    })
  })

  test("that were not read are not none", () => {
    expect(domainsLine(t, []).text).toBe("No domains yet")
    expect(domainsLine(t, [], "refused").text).toBe(refused)
    expect(domainsLine(t, [], "failed").text).toBe(failed)
    expect(domainsLine(t, [domain(true)], "failed").text).toBe(
      "1 domain, and more that couldn't be read",
    )
  })
})

describe("disks", () => {
  const row = (name: string, bytes?: number, used = true): StorageRow => ({
    key: name,
    bytes,
    claims: [{ name, services: used ? [fx.service()] : [], orphan: !used }],
  })
  const line = (
    rows: StorageRow[],
    read: Parameters<typeof disksLine>[3] = { usersUnread: false },
  ) => disksLine(t, rows, (bytes) => `${bytes} GiB`, read).text

  test("give the total and how many nothing uses", () => {
    expect(line([row("a", 20), row("b", 7, false)])).toBe("27 GiB in total, 1 unused")
  })

  test("do not pass off a part as the total", () => {
    expect(line([row("a", 27), row("b", undefined, false)])).toBe(
      "At least 27 GiB in total, 1 unused",
    )
    expect(line([row("a")])).toBe("1 disk")
    expect(line([row("a", 27)], { unread: "refused", usersUnread: true })).toBe(
      "At least 27 GiB in total, and more you don't have permission to read",
    )
  })

  test("are not called unused when their users were not read", () => {
    expect(line([row("a", 27, false)], { usersUnread: true })).toBe("27 GiB in total")
  })

  test("that were not read are not none", () => {
    expect(line([])).toBe("No disks yet")
    expect(line([], { unread: "refused", usersUnread: false })).toBe(refused)
  })
})

describe("backups", () => {
  const target = (over: Partial<Schemas.BackupCoverage> = {}): Schemas.BackupCoverage => ({
    target: { kind: "volume", name: "data" },
    state: "ok",
    scheduledBy: ["k8up:shop/data"],
    points: [],
    errors: [],
    ...over,
  })
  const bare = target({ state: "unscheduled", scheduledBy: [] })
  const line = (
    coverage: Schemas.BackupCoverage[],
    providers: Schemas.BackupProvider[] = [{ module: "k8up" }],
  ) =>
    backupsLine(t, {
      coverage,
      providers,
      errors: [],
      keysFrom: {},
      schedules: [],
      unscheduled: [],
    })

  test("say how many have a schedule, and how many fail", () => {
    expect(line([target()])).toEqual({ text: "1 of 1 scheduled" })
    expect(line([target(), bare])).toEqual({ text: "1 of 2 scheduled", health: "warn" })
    expect(line([target({ state: "failing" }), bare])).toEqual({
      text: "1 of 2 scheduled, 1 failing",
      health: "fail",
    })
    expect(line([bare])).toEqual({ text: "1 without a schedule", health: "warn" })
    expect(line([bare], [{ module: "k8up", error: status(404) }]).text).toBe(
      "No backup component installed",
    )
    expect(line([]).text).toBe("No disks or databases to back up yet")
  })

  test("that were not read do not count as missing", () => {
    expect(line([bare], [{ module: "k8up", error: status(403) }])).toEqual({ text: refused })
    expect(line([target({ ...bare, state: "unknown", errors: [status(422)] })])).toEqual({
      text: failed,
    })
  })
})

describe("recent changes", () => {
  const entry = (kind: Schemas.EntryKind, name: string): Schemas.TimelineEntry => ({
    at: "2026-10-24T09:00:00Z",
    kind,
    message: { key: "timeline" },
    workload: { kind: "Deployment", name },
  })
  const line = (items: Schemas.TimelineEntry[], errors: Schemas.Status[] = []) =>
    changesLine(t, { id: "", items, errors, truncated: false }, () => "2 days ago").text

  test("name the newest change, not a crash", () => {
    expect(line([entry("termination", "worker"), entry("release", "web")])).toBe(
      "web deployed a new version 2 days ago",
    )
    expect(line([entry("write", "api")])).toBe("api was changed 2 days ago")
  })

  test("that were not read are not none", () => {
    expect(line([entry("warning", "web")])).toBe("No recent changes")
    expect(line([], [status(403)])).toBe(refused)
  })
})

test("suggestions whose checks were refused are not none", () => {
  expect(suggestionsLine(t, 0).text).toBe("No suggestions")
  expect(suggestionsLine(t, 0, "refused").text).toBe(refused)
  expect(suggestionsLine(t, 2).text).toBe("2 suggestions")
})

test("a part most projects do not have shows once it has something or did not read", () => {
  const line = (items: string[], errors: Schemas.Status[] = [], error?: Schemas.Status) =>
    optionalLine(t, { items, error, errors }, { count: (all) => all.length, health: "warn" })
  expect(line([])).toBeUndefined()
  expect(line([], [], status(404))).toBeUndefined()
  expect(line([], [status(500)])).toEqual({ text: failed })
  expect(line(["a"], [status(500)])?.text).toContain("1")
  expect(line(["a"], [status(500)])).not.toEqual(line(["a"]))
})
