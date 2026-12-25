import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Database } from "@/model/databases"
import { fullDisks, projectDisks, sharedServer, withoutPod } from "@/model/project-disks"
import type { ProjectStorage } from "@/model/storage"
import * as fx from "@/test/fixtures"

const origin = fx.mount().origin

const volume = (claim: string) =>
  fx.mount({
    category: "persistent",
    kind: "PersistentVolumeClaim",
    mountPath: "/data",
    name: claim,
    object: { kind: "PersistentVolumeClaim", name: claim },
  })

const mounting = (name: string, claim: string) =>
  fx.service({
    name,
    containers: [{ name, image: "nginx", mounts: [volume(claim)] }],
  } as Partial<Schemas.Service>)

const orphan = (name: string): Schemas.Resource => ({
  kind: "PersistentVolumeClaim",
  name,
  id: `projects/shop/resources/PersistentVolumeClaim/${name}`,
  origin,
  attribution: { ownership: "orphan", owners: [] },
  provenance: {},
})

const onServer = (...claims: string[]): ProjectStorage => ({
  id: "projects/shop/storage",
  classes: { items: [] },
  claims: {
    items: claims.map((claim) => ({
      claim,
      origin,
      owned: false,
      mounted: false,
      pinned: true,
      node: "vps-1",
      ignoresSize: true,
    })),
  },
  newDiskSize: "5Gi",
  errors: [],
})

const usage = (claim: string, health: Schemas.VolumeUsage["health"]): Schemas.VolumeUsage => ({
  claim,
  health,
  capacityBytes: 100,
  usedBytes: 100,
  availableBytes: 0,
})

const disks = (
  services: Schemas.Service[],
  {
    resources = [] as Schemas.Resource[],
    databases = [] as Database[],
    storage = undefined as ProjectStorage | undefined,
    measured = [] as Schemas.VolumeUsage[],
    complete = true,
  } = {},
) => {
  const project = fx.project({ services, resources })
  return projectDisks({
    project,
    whole: project,
    storage,
    databases,
    usage: measured,
    complete,
  })
}

describe("the disks of a project", () => {
  test("is one disk for services that share a claim", () => {
    const found = disks([mounting("api", "files"), mounting("worker", "files")])

    expect(found.map((d) => [d.kind, d.kind === "service" && d.users.map((s) => s.name)])).toEqual([
      ["service", ["api", "worker"]],
    ])
  })

  test("keeps apart the replicas of two StatefulSets with a template of one name", () => {
    const set = (name: string) => ({ ...mounting(name, "data"), kind: "StatefulSet" as const })

    expect(disks([set("db"), set("redis")])).toHaveLength(2)
  })

  test("puts a database's claims together and what no Pod uses last", () => {
    const database = { name: "pg", claims: ["pg-1", "pg-2"] } as Database
    const found = disks([mounting("api", "files")], {
      databases: [database],
      resources: [orphan("old"), orphan("pg-1")],
      storage: onServer("old"),
    })

    expect(found.map((d) => [d.kind, d.disk.claims])).toEqual([
      ["service", ["files"]],
      ["database", ["pg-1", "pg-2"]],
      ["other", ["old"]],
    ])
  })

  test.each([
    ["no Pod mounts it", {}, true, [true, true]],
    ["a Pod without a service mounts it", { mounted: true }, true, [false, false]],
    ["the Pods could not be read", { mounted: undefined }, true, [false, false]],
    ["another object owns it", { owned: true }, true, [true, false]],
    ["a service or database could not be read", {}, false, [true, false]],
  ])("of no known user: when %s", (_, stored, complete, expected) => {
    const storage = onServer("old")
    if ("items" in storage.claims) storage.claims.items.forEach((c) => Object.assign(c, stored))
    const [old] = disks([], { resources: [orphan("old")], storage, complete })

    expect(old && [withoutPod(old), old.kind === "other" && old.removable]).toEqual(expected)
  })

  test("of a stopped service and a paused database have their user, not the lack of a Pod", () => {
    const stopped = { ...mounting("api", "files"), replicas: { desired: 0, ready: 0 } }
    const paused = { name: "pg", claims: ["pg-1"] } as Database
    const found = disks([stopped], { databases: [paused], storage: onServer("files", "pg-1") })

    expect(found.map((d) => [d.kind, withoutPod(d)])).toEqual([
      ["service", false],
      ["database", false],
    ])
  })

  test("says which disks are full", () => {
    const found = disks([mounting("api", "files"), mounting("web", "media")], {
      measured: [usage("files", "fail"), usage("media", "ok")],
    })

    expect(fullDisks(found).flatMap((d) => d.disk.claims)).toEqual(["files"])
  })

  test("speaks of one server's room only when every disk shares it", () => {
    const services = [mounting("api", "files"), mounting("web", "media")]
    const shared = disks(services, {
      storage: onServer("files", "media"),
      measured: [usage("files", "fail")],
    })

    expect(sharedServer(shared)).toBe("vps-1")
    expect(fullDisks(shared)).toEqual([])
    expect(sharedServer(disks(services, { storage: onServer("files") }))).toBeUndefined()
  })
})
