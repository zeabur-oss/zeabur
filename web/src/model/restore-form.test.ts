import { describe, expect, test } from "bun:test"

import { restoreChoice, type RestoreForm } from "@/model/restore-form"

const moments = [{ id: "b", at: "2026-10-26T02:00:00Z" }]
const range = { from: new Date("2026-10-20T02:00:00Z"), to: new Date("2026-10-26T08:55:00Z") }
const form: RestoreForm = {
  mode: "backup",
  backup: "b",
  into: "new",
  name: "copy",
  sure: false,
}
const choose = (change: Partial<RestoreForm>, nameProblem?: string) =>
  restoreChoice({ ...form, ...change }, moments, range, nameProblem)

describe("restoreChoice", () => {
  test("clears the current files only once that is ticked", () => {
    expect(choose({ into: "current" })).toBeUndefined()
    expect(choose({ into: "current", sure: true })?.into).toEqual({ type: "current" })
  })

  test("a new one needs a name that can be used, and no tick", () => {
    expect(choose({}, "taken")).toBeUndefined()
    expect(choose({})?.into).toEqual({ type: "new", name: "copy" })
  })

  test("a backup that is refused is not restored", () => {
    const refused = [{ id: "b", at: "2026-10-26T02:00:00Z", refused: "It is elsewhere." }]
    expect(restoreChoice(form, refused, undefined, undefined)).toBeUndefined()
  })

  test("a time has to be inside the range", () => {
    const at = (time: string) => choose({ mode: "time", time: new Date(time) })
    expect(at("2026-10-26T08:55:00Z")?.at).toBe("2026-10-26T08:55:00.000Z")
    expect(at("2026-10-26T08:55:01Z")).toBeUndefined()
    expect(at("2026-10-20T01:59:59Z")).toBeUndefined()
    expect(choose({ mode: "time" })).toBeUndefined()
  })
})
