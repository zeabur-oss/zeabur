import { describe, expect, test } from "bun:test"
import { createElement } from "react"
import { renderToString } from "react-dom/server"

import { useRestorePlanner } from "@/components/volume-restore"
import { DraftProvider, type Draft } from "@/components/plan/draft"

// Sonner closes a toast in the browser's next frame.
globalThis.requestAnimationFrame ??= (run) => Number(setTimeout(run))

describe("the steps after a restore", () => {
  test("open their plan at once instead of waiting in the page's draft", () => {
    const staged: unknown[] = []
    const draft: Draft = {
      changes: [],
      count: 0,
      parts: [],
      said: [],
      unsaid: [],
      generation: 0,
      unstage: () => {},
      discard: () => {},
      applied: () => {},
      notes: [],
      hold: () => {},
      withHeld: () => [],
      stage: (ask: unknown) => {
        staged.push(ask)
        return true
      },
    }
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
