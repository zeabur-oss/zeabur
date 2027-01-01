import { afterEach, describe, expect, test } from "bun:test"

import { applyPlan } from "@/model/apply"
import { ApiError, type Problem, type Schemas } from "@/api/client"
import { changesLeft, effectsOf, nextOf, unfinished, type Unfinished } from "@/model/effects"
import { fetching, plannedObject } from "@/test/fixtures"

const written = (name: string, verb = "patch"): Schemas.AppliedObject => ({
  apiVersion: "apps/v1",
  kind: "Deployment",
  name,
  verb,
})

const problem = (over: Partial<Problem>): Problem => ({
  type: "",
  title: "",
  status: 503,
  detail: "",
  fix: "",
  kind: "unavailable",
  summary: { key: "" },
  ...over,
})

const object = (name: string, over: Partial<Schemas.PlannedObject> = {}) =>
  plannedObject({
    target: { apiVersion: "apps/v1", kind: "Deployment", name, plural: "deployments" },
    write: { type: "patch", uid: "uid", operations: [] },
    changes: [{ path: "spec.replicas", before: "1", after: "2" }],
    uid: "u1",
    resourceVersion: "1",
    beforeYaml: "replicas: 1",
    ...over,
  })

const plan = (...objects: Schemas.PlannedObject[]) => ({ objects })

describe("how an apply ended", () => {
  const sent = globalThis.fetch
  afterEach(() => {
    globalThis.fetch = sent
  })
  const endOf = async (answer: () => Response) => {
    globalThis.fetch = fetching(answer)
    return (await applyPlan("shop", [], plan(object("web")))).end
  }
  const refusal = (over: Partial<Problem>) => () => {
    const body = problem({ status: 409, ...over })
    return Response.json(body, { status: body.status })
  }
  const refused = { step: 0, dryRun: false, object: written("web") }

  test.each([
    ["every write is confirmed", "done", () => Response.json({ applied: [] })],
    ["the project moved on", "changed", refusal({ kind: "changed" })],
    [
      "the project moved on after a write",
      "stopped",
      refusal({ kind: "changed", applied: [written("a")] }),
    ],
    ["the answer of one write is lost", "stopped", refusal({ unknown: written("web") })],
    ["a tool owns the object", "refused", refusal({ kind: "managed", managedBy: "Helm" })],
    ["a name is taken", "refused", refusal({ kind: "already-exists" })],
    [
      "the cluster fails at a write",
      "refused",
      refusal({ kind: "internal", status: 500, failed: refused }),
    ],
    ["Zeabur fails and names no write", "unknown", refusal({ kind: "internal", status: 500 })],
    [
      "a proxy answers for Zeabur",
      "unknown",
      () => new Response("<h1>Gateway Time-out</h1>", { status: 504 }),
    ],
    [
      "the connection drops",
      "unknown",
      () => {
        throw new TypeError("Failed to fetch")
      },
    ],
  ] as const)("%s: %s", async (_, end, answer) => {
    expect(await endOf(answer)).toBe(end)
  })
})

describe("what an apply that stopped had done", () => {
  test("a refused write is told apart from one whose answer was lost", () => {
    const failed = { step: 1, dryRun: false, object: written("b") }
    expect(effectsOf(problem({ applied: [written("a")], failed }))).toEqual({
      done: [written("a")],
      refused: written("b"),
      uncertain: undefined,
    })
    expect(effectsOf(problem({ failed, unknown: written("b") }))).toEqual({
      done: [],
      refused: undefined,
      uncertain: written("b"),
    })
  })

  test("nothing written, or an answer that names no write, has no effects to show", () => {
    expect(effectsOf(problem({}))).toBeUndefined()
    expect(
      effectsOf(problem({ failed: { step: 0, dryRun: true, object: written("a") } })),
    ).toBeUndefined()
  })
})

const stoppedWith = (over: Partial<Problem>): Unfinished =>
  unfinished(new ApiError(503, problem(over)))

describe("an apply that goes on from one that stopped", () => {
  const before = stoppedWith({ applied: [written("a")], unknown: written("b") })

  test("a request that got no further leaves what is known as it was", () => {
    const refused = unfinished(
      new ApiError(403, problem({ kind: "forbidden", status: 403 })),
      before,
    )
    expect(refused).toMatchObject({
      end: "stopped",
      lost: true,
      problem: { kind: "forbidden", applied: [written("a")], unknown: written("b") },
    })
    const silent = unfinished(new TypeError("Failed to fetch"), before)
    expect(silent).toMatchObject({
      end: "unknown",
      lost: true,
      problem: { applied: [written("a")] },
    })
  })

  test("a stop at a later write replaces it", () => {
    const failed = { step: 2, dryRun: false, object: written("c") }
    const applied = [written("a"), written("b")]
    const later = unfinished(new ApiError(503, problem({ applied, failed })), before)
    expect(later).toMatchObject({ end: "stopped", lost: false, problem: { applied } })
  })
})

describe("what the person can do next", () => {
  const applied = [written("a")]
  const failed = { step: 1, dryRun: false, object: written("b") }
  test.each([
    ["the cluster was busy", "send", { applied, failed }],
    ["an answer was lost", "send", { applied, failed, unknown: written("b") }],
    ["somebody changed the object", "review", { applied, failed, kind: "changed" }],
    ["something uses the object now", "review", { applied, failed: { ...failed, dryRun: true } }],
    [
      "an object is there, whoever created it",
      "skip",
      { applied, failed, unknown: { ...written("b", "create"), uid: "u" } },
    ],
    [
      "an object changed, whoever changed it",
      "review",
      { applied, failed, unknown: { ...written("b"), uid: "u" } },
    ],
  ] as const)("%s: %s", (_, next, over) => {
    expect(nextOf(stoppedWith(over as Partial<Problem>), [{}, {}])).toBe(next)
  })

  test("a service with some of its objects created goes on once the name of the next is free", () => {
    const ending = stoppedWith({
      kind: "already-exists",
      applied: [written("a", "create")],
      failed: { step: 1, dryRun: true, object: written("b", "create") },
    })
    expect(nextOf(ending, [{ change: 0 }, { change: 0 }])).toBe("send")
    expect(nextOf(ending, [{ change: 0 }, { change: 1 }])).toBe("review")
  })
})

test("a change is left while one of its objects is, whatever the order of the writes", () => {
  const changes = ["web", "a", "b"].map((name) => ({ op: "delete", name }) as Schemas.Change)
  const objects = [1, 2, 0, 2].map((change) => ({ change }))
  expect(changesLeft(changes, objects, 1)).toEqual([0, 2])
  expect(changesLeft(changes, objects, 3)).toEqual([2])
  expect(changesLeft(changes, [{}, ...objects], 2)).toEqual([0, 2])
})
