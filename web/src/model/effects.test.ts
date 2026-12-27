import { afterEach, describe, expect, test } from "bun:test"

import { applyPlan } from "@/model/apply"
import type { Problem, Schemas } from "@/api/client"
import { accepted, effectsOf, existsNow, leftOf, resumeOf, verdictOf } from "@/model/effects"
import { fetching, kubeObject, plannedObject } from "@/test/fixtures"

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

  test("nothing written, or an older server's answer, has no effects to show", () => {
    expect(effectsOf(problem({}))).toBeUndefined()
    expect(
      effectsOf(problem({ failed: { step: 0, dryRun: true, object: written("a") } })),
    ).toBeUndefined()
  })
})

describe("what a new plan is told of the one that stopped", () => {
  const deletion = (name: string) =>
    object(name, { uid: `u-${name}`, write: { type: "delete", resourceVersion: "1" } })
  const creation = (name: string) =>
    object(name, { uid: undefined, write: { type: "create", body: kubeObject() } })
  const said = (resume: ReturnType<typeof resumeOf>) =>
    resume.map(({ target, uid, deletes, done }) => [target.name, uid, deletes, done])

  test("every object is named, the confirmed ones as done with the uid they were written with", () => {
    const stopped = problem({
      applied: [{ ...written("a", "create"), uid: "u-new" }],
      unknown: written("b", "delete"),
    })
    expect(said(resumeOf(plan(creation("a"), deletion("b"), object("c")), stopped))).toEqual([
      ["a", "u-new", false, true],
      ["b", "u-b", true, false],
      ["c", "u1", false, false],
    ])
  })

  test("a second stop keeps what the first one had done", () => {
    const first = resumeOf(
      plan(deletion("a"), deletion("b"), deletion("c")),
      problem({ applied: [written("a", "delete")] }),
    )
    const second = resumeOf(
      plan(deletion("b"), deletion("c")),
      problem({ applied: [written("b", "delete")] }),
      first,
    )
    expect(said(second)).toEqual([
      ["a", "u-a", true, true],
      ["b", "u-b", true, true],
      ["c", "u-c", true, false],
    ])
  })

  test("an object taken as it is counts as done, whoever created it", () => {
    const stopped = resumeOf(
      plan(creation("a"), creation("b")),
      problem({ unknown: written("a", "create") }),
    )
    expect(said(accepted(stopped, written("a", "create")))).toEqual([
      ["a", undefined, false, true],
      ["b", undefined, false, false],
    ])
  })

  test("what the person edited in an object taken as created is still to write", () => {
    const edited = object("a", {
      write: { type: "apply", body: kubeObject({ kind: "Deployment" }) },
      changes: [],
    })
    const stopped = resumeOf(
      plan(creation("a"), edited),
      problem({ unknown: written("a", "create") }),
    )
    expect(accepted(stopped, written("a", "create")).map(({ done }) => done)).toEqual([true, false])
    expect(leftOf(plan(edited))).toEqual([edited])
  })

  test("an object that already is as asked is not left to write", () => {
    const asAsked = object("a", { changes: [] })
    expect(leftOf(plan(asAsked, object("b"), deletion("c"))).map((o) => o.target.name)).toEqual([
      "b",
      "c",
    ])
  })
})

describe("a write whose answer was lost, after a fresh plan", () => {
  const web = written("web")
  const reviewed = plan(object("web"))

  test("a default account patch stays unknown without a snapshot", () => {
    const target = {
      apiVersion: "v1",
      kind: "ServiceAccount",
      name: "default",
      plural: "serviceaccounts",
    }
    const creation = () =>
      plan(
        plannedObject({
          target,
          changes: [],
          uid: undefined,
          resourceVersion: undefined,
          beforeYaml: undefined,
          write: { type: "create", body: kubeObject({ kind: "ServiceAccount" }) },
        }),
      )
    expect(verdictOf({ ...target, verb: "patch" }, creation(), creation())).toBe("unread")
  })

  test("was not made when the object is as it was, though its status moved the version", () => {
    expect(verdictOf(web, reviewed, plan(object("web", { resourceVersion: "9" })))).toBe("notMade")
  })

  test("was made when nothing is left to change", () => {
    const now = object("web", { changes: [], beforeYaml: "replicas: 2" })
    expect(verdictOf(web, reviewed, plan(now))).toBe("made")
    expect(verdictOf(web, reviewed, plan())).toBe("made")
  })

  test("is not known when the object differs in another way", () => {
    expect(verdictOf(web, reviewed, plan(object("web", { beforeYaml: "replicas: 5" })))).toBe(
      "unsure",
    )
  })

  test("met another object when the uid is not the reviewed one", () => {
    expect(verdictOf(web, reviewed, plan(object("web", { uid: "u2" })))).toBe("replaced")
  })

  test("a deletion that may be under way is not called undone by its text", () => {
    const deletion = (resourceVersion: string) =>
      plan(
        object("web", { changes: [], resourceVersion, write: { type: "delete", resourceVersion } }),
      )
    const gone = written("web", "delete")
    expect(verdictOf(gone, deletion("1"), deletion("1"))).toBe("notMade")
    expect(verdictOf(gone, deletion("1"), deletion("2"))).toBe("unsure")
  })

  test("a refusal of the new plan speaks only for the object it is about", () => {
    const taken = (name: string) =>
      problem({
        kind: "already-exists",
        failed: { step: 0, dryRun: true, object: written(name, "create") },
      })
    expect(existsNow(written("web", "create"), taken("web"))).toBe(true)
    expect(existsNow(written("web", "create"), taken("api"))).toBe(false)
    expect(existsNow(written("web", "create"), problem({ kind: "already-exists" }))).toBe(false)
    expect(existsNow(written("web", "delete"), taken("web"))).toBe(false)
  })
})
