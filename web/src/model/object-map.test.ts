import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Ref } from "@/lib/objects"
import {
  alsoUsedBy,
  groupsOf,
  generatedOf,
  membersOf,
  purposeOf,
  reasonsOf,
  rootsOf,
  unplacedOf,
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

describe("the objects of a service", () => {
  const disk = ref("PersistentVolumeClaim", "data")
  const backup = ref("Backup", "last", "velero.io")
  const unknown = ref("Widget", "useful", "example.com")
  const groups = groupsOf(
    {
      ...placement,
      objects: [
        ...placement.objects,
        ...[backup, disk, unknown].map((object) => placed(object, [rootOf(api, "declared")])),
      ],
      relations: [
        ...placement.relations,
        relation(backup, disk, "owner", "metadata.ownerReferences"),
      ],
    },
    api,
  )

  test("lists each object once by purpose, including unfamiliar kinds", () => {
    expect(
      groups.map(({ section, rows }) => [
        section,
        rows.map((row) => row.generated?.kind ?? row.ref),
      ]),
    ).toEqual([
      ["traffic", [route, certificate, address]],
      ["running", [api, unknown, "Pod"]],
      ["variablesAndFiles", [shared, login]],
      ["data", [disk, backup]],
    ])
  })

  test("groups routes, scaling, files and backups by what they do", () => {
    const gateway = ref("HTTPRoute", "shop", "gateway.networking.k8s.io")
    const scale = ref("HorizontalPodAutoscaler", "extra", "autoscaling")
    const budget = ref("PodDisruptionBudget", "live", "policy")
    const files = ref("ConfigMap", "settings")
    const schedule = ref("ScheduledBackup", "daily", "postgresql.cnpg.io")
    const restore = ref("Restore", "yesterday", "velero.io")
    const objects = [gateway, scale, budget, files, schedule, restore].map((object) =>
      placed(object, [rootOf(api, "declared")]),
    )
    const grouped = groupsOf(
      {
        ...placement,
        objects: [placed(api, [rootOf(api)]), ...objects],
        relations: [relation(api, files, "volume", "spec.template.spec.volumes")],
      },
      api,
    )
    expect(grouped.map(({ section, rows }) => [section, rows.map((row) => row.ref)])).toEqual([
      ["traffic", [gateway]],
      ["running", [api, scale, budget]],
      ["variablesAndFiles", [files]],
      ["data", [schedule, restore]],
    ])
  })

  test("keeps the missing certificate under the domain", () => {
    expect(groups[0]?.rows[1]).toMatchObject({
      ref: certificate,
      child: true,
      absent: "missing",
      purpose: "certificate",
    })
  })

  test("puts the child below its owner even when it comes first", () => {
    expect(groups.at(-1)?.rows).toMatchObject([
      { ref: disk, child: false },
      { ref: backup, child: true },
    ])
  })
})

describe("what a root runs", () => {
  const generated = [
    { group: "", kind: "Pod", count: 2 },
    { group: "batch", kind: "Job", count: 5 },
  ]
  const runs = (root: Ref) => generatedOf([placed(root, [rootOf(root)], { generated })], root)

  test("is the runs of a CronJob, not their pods", () => {
    expect(runs(ref("CronJob", "report", "batch"))).toMatchObject({ kind: "Job", count: 5 })
  })

  test("is the pods of a database, not the jobs that set it up", () => {
    expect(runs(db)).toMatchObject({ kind: "Pod", count: 2 })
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
