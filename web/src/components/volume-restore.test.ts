import { describe, expect, test } from "bun:test"
import { createElement } from "react"
import { renderToString } from "react-dom/server"

import { useRestorePlanner } from "@/components/volume-restore"
import { DraftProvider, type Draft } from "@/components/plan/draft"

describe("the steps after a restore", () => {
  test("open their plan at once instead of waiting in the page's draft", () => {
    const staged: unknown[] = []
    const draft = {
      stage: (ask: unknown) => {
        staged.push(ask)
        return true
      },
    } as unknown as Draft
    let waited: boolean | undefined
    function Step() {
      const planner = useRestorePlanner("memos")
      waited ??= planner.plan({ title: "Start memos", changes: [] })
      return null
    }
    renderToString(createElement(DraftProvider, { draft, children: createElement(Step) }))
    expect(waited).toBe(false)
    expect(staged).toEqual([])
  })
})
