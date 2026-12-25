import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Ref } from "@/lib/objects"
import {
  alsoUsedBy,
  GENERATED,
  mapOf,
  membersOf,
  purposeOf,
  reasonsOf,
  rootsOf,
  unplacedOf,
  type Box,
  type Placed,
  type Placement,
} from "@/model/object-map"

const ref = (kind: string, name: string, group = ""): Ref => ({ group, kind, name })
const api = ref("Deployment", "api", "apps")
const web = ref("Deployment", "web", "apps")
const db = ref("Cluster", "db", "postgresql.cnpg.io")
const route = ref("Ingress", "api", "networking.k8s.io")
const address = ref("Service", "api")
const shared = ref("ConfigMap", "shared")
const login = ref("Secret", "db-app")
const certificate = ref("Secret", "api-tls")
const old = ref("ConfigMap", "old")

const rootOf = (
  object: Ref,
  rule?: Schemas.RelationKind,
  kind: Schemas.PlacementRootKind = "service",
): Schemas.PlacementRoot => ({ kind, object, rule })

const placed = (
  object: Ref,
  roots: Schemas.PlacementRoot[],
  more: Partial<Placed> = {},
): Placed => ({
  object,
  apiVersion: object.group ? `${object.group}/v1` : "v1",
  resource: `${object.kind.toLowerCase()}s`,
  roots,
  ...more,
})

const relation = (
  from: Ref,
  to: Ref,
  kind: Schemas.RelationKind,
  field: string,
  target: Schemas.ObjectRelation["target"] = "found",
): Schemas.ObjectRelation => ({ from, to, kind, fieldPaths: [field], target })

const placement: Placement = {
  objects: [
    placed(old, [], { unplaced: { reason: { type: "notReferenced" }, tiedBy: [] } }),
    placed(shared, [rootOf(api, "envImport"), rootOf(web, "envImport")]),
    placed(login, [rootOf(db, "owner", "database"), rootOf(api, "envReference")]),
    placed(address, [rootOf(api, "selector")]),
    placed(route, [rootOf(api, "route")]),
    placed(web, [rootOf(web)]),
    placed(api, [rootOf(api)], { generated: [{ group: "", kind: "Pod", count: 3 }] }),
    placed(db, [rootOf(db, undefined, "database")]),
  ],
  relations: [
    relation(route, address, "route", "spec.rules"),
    relation(route, certificate, "route", "spec.tls[0].secretName", "missing"),
    relation(address, api, "selector", "spec.selector"),
    relation(api, shared, "envImport", "spec.template.spec.containers[0].envFrom[0]"),
    relation(web, shared, "envImport", "spec.template.spec.containers[0].envFrom[0]"),
    relation(api, login, "envReference", "spec.template.spec.containers[0].env[0]"),
    relation(login, db, "owner", "metadata.ownerReferences"),
  ],
  other: [],
  columns: [],
  errors: [],
}

const objectOf = (wanted: Ref) => {
  const found = placement.objects.find((o) => o.object === wanted)
  if (!found) throw new Error(`no ${wanted.name}`)
  return found
}
const nameOf = (box: Box | undefined) => {
  if (box?.type === "object") return box.placed.object.name
  if (box?.type === "absent") return box.ref.name
  return box?.id
}

describe("the objects of a project", () => {
  test("are listed under what the person made", () => {
    expect(rootsOf(placement).map((o) => o.object.name)).toEqual(["web", "api", "db"])
    expect(unplacedOf(placement).map((o) => o.object.name)).toEqual(["old"])
  })

  test("belong to every service that uses them", () => {
    expect(membersOf(placement, web).map((o) => o.object)).toEqual([web, shared])
    expect(alsoUsedBy(objectOf(shared), api)).toEqual(["web"])
    // Its database makes it; that does not use it.
    expect(alsoUsedBy(objectOf(login), api)).toEqual([])
  })

  test("are named for what they do", () => {
    const purpose = (object: Ref) => purposeOf(placement, objectOf(object))
    expect(purpose(route)).toBe("domain")
    expect(purpose(address)).toBe("address")
    expect(purpose(api)).toBe("runs")
    expect(purpose(db)).toBe("database")
    expect(purpose(shared)).toBe("sharedVariables")
    expect(purpose(login)).toBe("login")
  })
})

describe("the map of a service", () => {
  const map = mapOf(placement, api)

  test("follows a request from the domain to the replicas", () => {
    expect(map.path.map((column) => column.map(nameOf))).toEqual([
      ["api"],
      ["api"],
      ["api"],
      [GENERATED],
    ])
    expect(map.path.map(([box]) => box?.type === "object" && box.placed.object.kind)).toEqual([
      "Ingress",
      "Service",
      "Deployment",
      false,
    ])
  })

  test("shows an object that is named but does not exist, first under what names it", () => {
    expect(map.uses.map(nameOf)).toEqual(["api-tls", "shared", "db-app"])
    expect(map.uses[0]).toMatchObject({ type: "absent", purpose: "certificate", target: "missing" })
  })

  test("draws only the relations inside it", () => {
    const ends = map.lines.flatMap(({ from, to }) => [from, to])
    expect(ends.some((id) => id.includes("web") || id.includes("Cluster"))).toBe(false)
  })

  test("puts many objects of one kind in one box", () => {
    const many = Array.from({ length: 6 }, (_, n) => ref("ConfigMap", `c${n}`))
    const big: Placement = {
      ...placement,
      objects: [
        ...placement.objects,
        ...many.map((object) => placed(object, [rootOf(api, "volume")])),
      ],
      relations: [
        ...placement.relations,
        ...many.map((object) => relation(api, object, "volume", "spec.template.spec.volumes[0]")),
      ],
    }
    const { uses, lines } = mapOf(big, api)
    const [group] = uses.filter((box) => box.type === "group")
    expect(group?.members.map((m) => m.object.name)).toEqual(expect.arrayContaining(["c0", "c5"]))
    expect(lines.filter(({ to }) => to === group?.id)).toEqual([
      { from: expect.any(String), to: expect.any(String) },
    ])
  })
})

describe("what a root runs", () => {
  const generated = [
    { group: "", kind: "Pod", count: 2 },
    { group: "batch", kind: "Job", count: 5 },
  ]
  const boxOf = (root: Ref) =>
    mapOf(
      { ...placement, objects: [placed(root, [rootOf(root)], { generated })], relations: [] },
      root,
    ).path.at(-1)

  test("is the runs of a CronJob, not their pods", () => {
    expect(boxOf(ref("CronJob", "report", "batch"))).toMatchObject([{ kind: "Job", count: 5 }])
  })

  test("is the pods of a database, not the jobs that set it up", () => {
    expect(boxOf(db)).toMatchObject([{ kind: "Pod", count: 2 }])
  })
})

test("the reasons name the field, the object that holds it and the other end", () => {
  expect(reasonsOf(placement, shared, api)).toEqual([
    {
      holder: api,
      field: "spec.template.spec.containers[0].envFrom[0]",
      other: api,
      own: false,
    },
  ])
  expect(reasonsOf(placement, address, api).map(({ own, other }) => [own, other.kind])).toEqual([
    [false, "Ingress"],
    [true, "Deployment"],
  ])
})
