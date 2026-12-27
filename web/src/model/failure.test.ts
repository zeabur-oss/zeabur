import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { changeBefore, topicOf } from "@/model/failure"

const failure = (changes: Schemas.ChangeBefore[]): Schemas.ServiceFailure => ({
  id: "failure",
  justBefore: "changed",
  since: "2026-10-26T08:48:59Z",
  changes,
  checks: [],
  errors: [],
})
const settings = { at: "2026-10-26T08:47:20Z", changed: [{ key: "timeline.changed.settings" }] }
const image = {
  at: "2026-10-26T08:47:00Z",
  changed: [{ key: "release.changed.image" }],
  images: [{ before: "shop:1", after: "shop:2" }],
}

test("a change is dated by the whole minutes before the failure", () => {
  expect(changeBefore(failure([image]), 1)).toStrictEqual({ change: image, minutes: 1 })
  const late = { ...image, at: "2026-10-26T08:48:30Z" }
  expect(changeBefore(failure([late]), 0)?.minutes).toBe(0)
})

test("after more stops the time of the first is not known", () => {
  expect(changeBefore(failure([image]), 6)).toStrictEqual({ change: image, minutes: undefined })
})

test("of one deployment, the new image is named", () => {
  expect(changeBefore(failure([settings, image]), 1)?.change).toBe(image)
  const older = { ...image, at: "2026-10-26T08:40:00Z" }
  expect(changeBefore(failure([settings, older]), 1)?.change).toBe(settings)
})

test("without a change just before, none is named", () => {
  expect(changeBefore({ ...failure([image]), justBefore: "nothing" }, 1)).toBeUndefined()
})

test("a check is named by what it looked at", () => {
  expect(topicOf({ outcome: "fine", message: { key: "failure.check.memory.fine" } })).toBe("memory")
})
