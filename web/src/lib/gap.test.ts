import { expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { gapText } from "@/lib/gap"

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
