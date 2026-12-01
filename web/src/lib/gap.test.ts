import { expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import type { Schemas } from "@/api/client"
import { gapText, gapsText, hasGaps } from "@/lib/gap"

const t = translator(en)

test("a gap that is not set and one that does not read are worded apart", () => {
  const base = { path: "spec.hostnames", version: "Gateway API v1.4" }
  expect(gapText(t, { ...base, reason: { type: "unset" } })).toBe(
    "spec.hostnames is not set (Gateway API v1.4)",
  )
  expect(gapText(t, { ...base, object: "store", reason: { type: "unread", error: "bad" } })).toBe(
    "store spec.hostnames cannot be read (Gateway API v1.4): bad",
  )
})

test("gaps are listed in one line, and a missing list has none", () => {
  const gaps: Schemas.ViewGap[] = [
    { path: "spec.backup.schedule", version: "K8up v2.16.1", reason: { type: "unset" } },
    { path: "", version: "K8up v2.16.1", reason: { type: "unread", error: "bad" } },
  ]
  expect(hasGaps(undefined)).toBe(false)
  expect(hasGaps([])).toBe(false)
  expect(hasGaps(gaps)).toBe(true)
  expect(gapsText(t, gaps)).toBe(
    "spec.backup.schedule is not set (K8up v2.16.1); " + " cannot be read (K8up v2.16.1): bad",
  )
})
