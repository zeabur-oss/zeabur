import { afterEach, expect, test } from "bun:test"
import { toast } from "sonner"

import type { Problem, Schemas } from "@/api/client"
import { changedRecently } from "@/api/query-client"
import { carryOut } from "@/components/plan/outcome"
import { stopped } from "@/components/plan/shell"
import { echoT, fetching, plannedObject } from "@/test/fixtures"

// Sonner closes a toast in the browser's next frame.
globalThis.requestAnimationFrame ??= (run) => Number(setTimeout(run))

/** A plan that writes `objects` and is applied at once. */
const planOf = (objects: Schemas.PlannedObject[]) =>
  ({
    objects,
    warnings: [],
    decision: { answer: "apply", reasons: [] },
  }) as Partial<Schemas.PlanResponse> as Schemas.PlanResponse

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
    plan: planOf([]),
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

test("the rest of an apply is sent as it was reviewed, with what is done", async () => {
  const bodies: Schemas.ApplyRequest[] = []
  const done = { apiVersion: "v1", kind: "ConfigMap", name: "a", verb: "create", uid: "u" }
  const failed = { step: 1, dryRun: false, object: { ...done, name: "b", uid: undefined } }
  const target = (name: string) => ({
    apiVersion: "v1",
    kind: "ConfigMap",
    plural: "configmaps",
    name,
  })
  const objects = ["a", "b"].map((name) => plannedObject({ target: target(name) }))
  const answers = [
    Response.json(
      { ...(await refusal("unavailable")().json()), applied: [done], failed },
      { status: 503 },
    ),
    Response.json({ applied: [] }),
  ]
  const answer = async (_: unknown, init?: RequestInit) => {
    bodies.push(JSON.parse(String(init?.body)))
    return answers.shift() ?? Response.error()
  }
  globalThis.fetch = Object.assign(answer, { preconnect: fetch.preconnect })
  await carryOut({
    project: "rest",
    plan: planOf(objects),
    ask: { title: "Create", changes: [] },
    t: echoT,
    locale: "en",
    reopen: () => undefined,
  })
  const stop = stopped.get()
  if (!stop) throw new Error("the apply did not stop")
  await carryOut(stop.confirmed, stop.ending)
  const [first, second] = bodies
  expect(second?.writes).toEqual(first?.writes ?? [])
  expect(second?.done).toEqual([done])
  expect(second?.lost).toBe(false)
})

test("a service made public without HTTPS says so once it is done", async () => {
  globalThis.fetch = fetching(() => Response.json({ applied: [] }))
  const plan: Schemas.PlanResponse = {
    ...planOf([]),
    warnings: [{ type: "httpOnly", hostname: "shop.example.com", reason: "noIssuer" }],
  }
  await carryOut({
    project: "public",
    plan,
    ask: { title: "Make web public", changes: [] },
    t: echoT,
    locale: "en",
    reopen: () => undefined,
  })
  const said = toast.getHistory().at(-1)
  expect(said && "description" in said && said.description).toContain("warn.httpOnlyNoIssuer")
})
