import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { saidEdit, type Draft, type SaidEdit } from "@/components/plan/draft"
import { describeDraft } from "@/components/plan/draft-words"
import type { Translate } from "@/i18n"

const t: Translate = (key, ...args: unknown[]) =>
  args.length > 0 ? `${key}(${args.map(String).join(", ")})` : key

const words = (said: SaidEdit[], unsaid: Draft["unsaid"] = [], changes: Schemas.Change[] = []) =>
  describeDraft(
    t,
    { said, unsaid, count: said.length + unsaid.length, withHeld: () => changes },
    { containers: [] },
  )

test("one edit is the bar's label, and more are counted and listed", () => {
  const [replicas, memory] = [saidEdit("Replicas", "2", "3"), saidEdit("Memory", "1", "2")]
  expect(words([replicas])).toEqual({ edits: [{ name: "Replicas", value: "2 → 3" }] })
  expect(words([replicas, memory])).toEqual({ label: "draft.count(2)", edits: [replicas, memory] })
})

test("an edit without words of its own is named by its part, in the page's order", () => {
  const replicas = saidEdit("Replicas", "2", "3")
  expect(words([replicas], ["storage", "networking"]).edits).toEqual([
    replicas,
    { name: "part.networking" },
    { name: "part.storage" },
  ])
})
