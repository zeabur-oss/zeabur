import { expect, test } from "bun:test"

import { minutesBefore, topicOf } from "@/model/failure"

test("a change is dated by the whole minutes before the failure", () => {
  expect(minutesBefore("2026-10-26T08:47:00Z", "2026-10-26T08:48:59Z")).toBe(1)
  expect(minutesBefore("2026-10-26T08:47:00Z", "2026-10-26T08:47:30Z")).toBe(0)
})

test("a check is named by what it looked at", () => {
  expect(topicOf({ outcome: "fine", message: { key: "failure.check.memory.fine" } })).toBe("memory")
})
