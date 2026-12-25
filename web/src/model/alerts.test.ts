import { describe, expect, test } from "bun:test"

import { folded, hasNews } from "@/model/alerts"
import { falcoAlert } from "@/test/fixtures"

const alert = (pod?: string) => falcoAlert({ pod })

describe("repeats", () => {
  test("the same rule on the same container and command is one row, the newest", () => {
    const shell = (time: string, command = "sh") =>
      falcoAlert({
        rule: "Terminal shell in container",
        pod: "web-1",
        container: "web",
        command,
        happenedAt: time,
      })
    const rows = folded([shell("3"), shell("2", "bash"), shell("1")])
    expect(rows.map((r) => [r.alert.happenedAt, r.count])).toEqual([
      ["3", 2],
      ["2", 1],
    ])
  })
})

describe("whether a reading of the reports has news", () => {
  const gap = { code: 422, reason: "Invalid", message: "results is not set" }
  test("alerts, or fields that did not read, but not an empty reading", () => {
    expect(hasNews({ items: [], errors: [] })).toBe(false)
    expect(hasNews({ items: [alert()], errors: [] })).toBe(true)
    expect(hasNews({ items: [], errors: [gap] })).toBe(true)
  })
})
