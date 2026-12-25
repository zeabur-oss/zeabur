import { afterEach, expect, test } from "bun:test"

import type { Problem, Schemas } from "@/api/client"
import { changedRecently } from "@/api/queries"
import { carryOut } from "@/components/plan/outcome"
import { stopped } from "@/components/plan/shell"
import { echoT, fetching } from "@/test/fixtures"

// Sonner closes a toast in the browser's next frame.
globalThis.requestAnimationFrame ??= (run) => Number(setTimeout(run))

const sent = globalThis.fetch
afterEach(() => {
  globalThis.fetch = sent
  stopped.set(null)
})

/** Applies a plan of `project` that gets `answer`; whether it is reviewed again. */
async function apply(project: string, answer: () => Response) {
  globalThis.fetch = fetching(answer)
  let reviewed = false
  await carryOut({
    project,
    plan: { objects: [] } as Partial<Schemas.PlanResponse> as Schemas.PlanResponse,
    ask: { title: "Scale api", changes: [] },
    t: echoT,
    locale: "en",
    navigate: () => undefined,
    reopen: () => (reviewed = true),
  })
  return reviewed
}

const refusal = (kind: Problem["kind"]) => () =>
  Response.json(
    {
      type: `/problems/${kind}`,
      kind,
      title: "",
      detail: "",
      fix: "",
      status: 409,
      summary: { key: "" },
    },
    { status: 409 },
  )

test("an apply that got no answer is said to be unknown, and the project is read again", async () => {
  await apply("lost", () => {
    throw new TypeError("Failed to fetch")
  })
  expect(stopped.get()?.ending.end).toBe("unknown")
  expect(changedRecently("lost")).toBe(true)
})

test("an apply the project moved on from is reviewed again", async () => {
  expect(await apply("moved", refusal("changed"))).toBe(true)
  expect(changedRecently("moved")).toBe(true)
  expect(stopped.get()).toBeNull()
})

test("a refused apply wrote nothing, so the page stays as it is", async () => {
  expect(await apply("refused", refusal("forbidden"))).toBe(false)
  expect(changedRecently("refused")).toBe(false)
  expect(stopped.get()).toBeNull()
})
