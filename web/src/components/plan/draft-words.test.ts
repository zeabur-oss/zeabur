import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Draft } from "@/components/plan/draft"
import { describeDraft } from "@/components/plan/draft-words"
import type { Translate } from "@/i18n"

const t: Translate = (key, ...args: unknown[]) =>
  args.length > 0 ? `${key}(${args.map(String).join(", ")})` : key

const words = (said: string[], unsaid: Draft["unsaid"] = [], changes: Schemas.Change[] = []) =>
  describeDraft(
    t,
    { said, unsaid, count: said.length + unsaid.length, withHeld: () => changes },
    { containers: [] },
  )

test("one edit is the bar's label, and more are counted and listed", () => {
  expect(words(["Replicas 2 → 3"])).toEqual({ label: "Replicas 2 → 3" })
  expect(words(["Replicas 2 → 3", "Memory 1 → 2"])).toEqual({
    label: "draft.count(2)",
    detail: "common.list(Replicas 2 → 3,Memory 1 → 2)",
  })
})

test("an edit without words of its own is named by its part, in the page's order", () => {
  expect(words(["Replicas 2 → 3"], ["storage", "networking"]).detail).toBe(
    "common.list(Replicas 2 → 3,part.networking,part.storage)",
  )
})
