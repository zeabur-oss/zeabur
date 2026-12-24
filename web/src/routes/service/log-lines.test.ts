import { describe, test, expect } from "bun:test"

import { chartOf, matchLines, parseLine } from "@/routes/service/log-lines"

describe("parseLine", () => {
  test("splits a UTC timestamp off the line", () => {
    const line = parseLine("2026-11-23T10:42:12.165Z listening on :5432")
    expect(line.text).toBe("listening on :5432")
    expect(line.time).toBe(Date.parse("2026-11-23T10:42:12.165Z"))
  })

  test("splits a timestamp with an offset off the line", () => {
    const line = parseLine("2026-11-23T18:42:12.165669457+08:00 listening on :5432")
    expect(line.text).toBe("listening on :5432")
    expect(line.time).toBe(Date.parse("2026-11-23T10:42:12.165Z"))
  })
})

describe("the search", () => {
  const lines = ["GET /healthz 200", "GET /orders 500"].map((line) => parseLine(line))
  const found = (filter: string) => matchLines(lines, filter).map((line) => line.text)

  test("keeps the lines that hold the words, in any case", () => {
    expect(found("ORDERS")).toEqual(["GET /orders 500"])
    expect(found(" ")).toHaveLength(2)
  })

  test("leaves lines out after a dash", () => {
    expect(found("-healthz")).toEqual(["GET /orders 500"])
  })
})

describe("the chart", () => {
  test("puts each line at its time, by how bad it is", () => {
    const lines = [
      "2026-11-23T10:00:00Z started",
      "2026-11-23T10:00:01Z warning: slow",
      "2026-11-23T11:00:00Z error: lost the database",
    ].map((line) => parseLine(line))
    const { buckets, span } = chartOf(lines, lines)
    expect(buckets[0]).toEqual({ error: 0, warning: 1, normal: 1 })
    expect(buckets.at(-1)).toEqual({ error: 1, warning: 0, normal: 0 })
    expect(span?.to).toBe(Date.parse("2026-11-23T11:00:00Z"))
  })
})
