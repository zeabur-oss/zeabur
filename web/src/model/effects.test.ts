import { describe, expect, test } from "bun:test"

import type { Problem, Schemas } from "@/api/client"
import { effectsOf, restOf, verdictOf, verdictOfRefusal, withoutRefused } from "@/model/effects"
import { kubeObject, plannedObject } from "@/test/fixtures"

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
    write: { type: "patch", operations: [] },
    changes: [{ path: "spec.replicas", before: "1", after: "2" }],
    uid: "u1",
    resourceVersion: "1",
    beforeYaml: "replicas: 1",
    ...over,
  })

const plan = (...objects: Schemas.PlannedObject[]) => ({ objects })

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

describe("what is left to do", () => {
  const create = (name: string): Schemas.Change => ({ op: "create", yaml: name })
  const changes = ["a", "b", "c"].map(create)
  const reviewed = plan(
    ...["a", "b", "c"].map((name, change) =>
      object(name, { change, write: { type: "create", body: kubeObject() } }),
    ),
  )

  test("a confirmed creation is not planned again, and the rest keeps its place", () => {
    const rest = restOf(
      changes,
      reviewed,
      problem({
        applied: [written("a", "create")],
        unknown: written("b", "create"),
        failed: { step: 1, dryRun: false, object: written("b", "create") },
      }),
    )
    expect(rest.changes).toEqual([create("b"), create("c")])
    expect(rest.uncertain).toEqual({ object: written("b", "create"), change: 0 })
    expect(rest.notSent.map(({ name }) => name)).toEqual(["c"])
  })

  test("a service whose objects are partly created is finished object by object", () => {
    const service = { op: "createImageService", name: "a" } as Schemas.Change
    const made = (name: string, over: Partial<Schemas.PlannedObject> = {}) =>
      object(name, {
        change: 0,
        write: { type: "create", body: kubeObject({ kind: name }) },
        ...over,
      })
    const stopped = problem({ applied: [written("a", "create")], unknown: written("b", "create") })
    const rest = restOf([service], plan(made("a"), made("b"), made("c")), stopped)
    expect(rest.changes).toEqual([
      { op: "create", object: kubeObject({ kind: "b" }) },
      { op: "create", object: kubeObject({ kind: "c" }) },
    ])
    expect(rest.uncertain?.change).toBe(0)

    const filled = made("c", { fills: [{ type: "deployKey" }] })
    expect(restOf([service], plan(made("a"), made("b"), filled), stopped).changes).toEqual([])
    const untouched = problem({ unknown: written("a", "create") })
    expect(restOf([service], plan(made("a"), filled), untouched).changes).toEqual([service])
  })

  test("a deletion that is partly done asks only for the objects still to delete", () => {
    const deletion = (name: string) =>
      object(name, { write: { type: "delete", resourceVersion: "1" } })
    const web: Schemas.Change = {
      op: "delete",
      resource: { group: "apps", version: "v1", resource: "deployments" },
      name: "a",
      owned: true,
    }
    const rest = restOf(
      [web],
      plan(deletion("a"), deletion("b")),
      problem({ applied: [written("a", "delete")] }),
    )
    expect(rest.changes).toEqual([{ op: "delete", resource: web.resource, name: "b" }])

    const edited = plan(deletion("a"), object("stays"))
    const stopped = problem({ applied: [written("a", "delete")] })
    expect(restOf([web], edited, stopped).changes).toEqual([])
  })

  test("the deletion of a project is asked for again as it was", () => {
    const project: Schemas.Change = { op: "deleteProject" }
    const namespace = object("shop", { write: { type: "delete", resourceVersion: "1" } })
    const rest = restOf([project], plan(namespace), problem({ unknown: written("shop", "delete") }))
    expect(rest.changes).toEqual([project])
    expect(rest.uncertain?.change).toBe(0)
  })

  test("goes on without a change whose object is already gone or there, and no other", () => {
    const refused = (kind: Problem["kind"], change: number) => problem({ kind, at: { change } })
    expect(withoutRefused(changes, refused("not-found", 1))).toEqual([create("a"), create("c")])
    expect(withoutRefused(changes, refused("invalid", 1))).toBeUndefined()
    expect(withoutRefused(changes.slice(0, 1), refused("already-exists", 0))).toBeUndefined()
  })

  test("a change that writes several objects is planned again whole", () => {
    const edit: Schemas.Change = {
      op: "scale",
      workload: { kind: "Deployment", name: "a" },
      replicas: 2,
    }
    const rest = restOf(
      [edit],
      plan(object("a", { change: 0 }), object("b", { change: 0 })),
      problem({ applied: [written("a")] }),
    )
    expect(rest.changes).toEqual([edit])
    expect(rest.uncertain).toBeUndefined()

    // The plan names only the objects that a change creates.
    const build: Schemas.Change = { op: "removeBuild", workload: edit.workload }
    const mixed = plan(object("a", { change: 0 }), object("web"))
    expect(restOf([build], mixed, problem({ applied: [written("a", "create")] })).changes).toEqual([
      build,
    ])
  })
})

describe("a write whose answer was lost, after a fresh plan", () => {
  const web = written("web")
  const reviewed = plan(object("web"))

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
    const at = (kind: Problem["kind"], change?: number) =>
      problem({ kind, at: change === undefined ? undefined : { change } })
    const deleted = { object: written("web", "delete"), change: 0 }
    const created = { object: written("web", "create"), change: 1 }
    expect(verdictOfRefusal(deleted, at("not-found", 0))).toBe("made")
    expect(verdictOfRefusal(created, at("already-exists", 1))).toBe("exists")
    expect(verdictOfRefusal(created, at("already-exists", 0))).toBeUndefined()
    expect(verdictOfRefusal(deleted, at("unavailable"))).toBeUndefined()
  })
})
