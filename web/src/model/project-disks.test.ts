import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { fullDisks, mountOf, projectDisks, sharedServer } from "@/model/project-disks"
import type { ProjectStorage } from "@/model/storage"
import * as fx from "@/test/fixtures"

const origin = fx.mount().origin

const disk = (key: string, usedBy: Schemas.DiskUse): Schemas.Disk => ({
  key,
  usedBy,
  claims: [key],
})

const mounted = (claim: string, ...names: string[]) =>
  disk(claim, {
    type: "service",
    users: names.map((name) => ({ kind: "Deployment", name })),
    container: "app",
    mountPath: "/data",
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
  found: Schemas.Disk[],
  {
    services = [] as Schemas.Service[],
    storage = undefined as ProjectStorage | undefined,
    measured = [] as Schemas.VolumeUsage[],
  } = {},
) => projectDisks(found, services, storage, measured)

describe("the disks of a project", () => {
  test("have the icon and the name of the services they are for", () => {
    const web = fx.service({ name: "web", displayName: "Shop", role: "web" })
    const [files] = disks([mounted("files", "web", "gone")], { services: [web] })

    expect(files?.kind === "service" && files.users).toEqual([
      web,
      { kind: "Deployment", name: "gone", role: "worker" },
    ])
  })

  test("open at their own mount when two of them have the same first claim", () => {
    const claim = {
      kind: "PersistentVolumeClaim",
      object: { kind: "PersistentVolumeClaim", name: "data-db-0" },
    }
    const made = fx.mount({ ...claim, mountPath: "/data", claimName: "data" })
    const named = fx.mount({ ...claim, mountPath: "/copy", claimName: "data-db-0" })
    const db = fx.service({
      kind: "StatefulSet",
      name: "db",
      containers: [fx.container({ name: "app", mounts: [made, named] })],
    })
    const at = (key: string, mountPath: string) =>
      disk(key, { type: "service", users: [db], container: "app", mountPath })
    const found = disks([at("StatefulSet/db/data", "/data"), at("data-db-0", "/copy")], {
      services: [db],
    })

    expect(found.map((d) => mountOf(d, [db])?.mount)).toEqual([made, named])
  })

  test("come with what no Pod uses last", () => {
    const found = disks([disk("old", { type: "other" }), mounted("files", "web")], {
      storage: onServer("old", "files"),
    })

    expect(found.map((d) => d.key)).toEqual(["files", "old"])
  })

  test.each([
    ["the server says so and no Pod mounts it", true, false, true],
    ["a Pod has come since", true, true, false],
    ["its Pods could not be read since", true, undefined, false],
    ["the server does not say so", undefined, false, false],
  ])("can be deleted only when %s", (_, removable, isMounted, expected) => {
    const storage = onServer("old")
    if ("items" in storage.claims)
      storage.claims.items.forEach((c) => Object.assign(c, { mounted: isMounted }))
    const [old] = disks([disk("old", { type: "other", removable })], { storage })

    expect(old?.kind === "other" && Boolean(old.removable)).toBe(expected)
  })

  test("says which disks are full", () => {
    const found = disks([mounted("files", "api"), mounted("media", "web")], {
      measured: [usage("files", "fail"), usage("media", "ok")],
    })

    expect(fullDisks(found).flatMap((d) => d.disk.claims)).toEqual(["files"])
  })

  test("speaks of one server's room only when every disk shares it", () => {
    const found = [mounted("files", "api"), mounted("media", "web")]
    const shared = disks(found, {
      storage: onServer("files", "media"),
      measured: [usage("files", "fail")],
    })

    expect(sharedServer(shared)).toBe("vps-1")
    expect(fullDisks(shared)).toEqual([])
    expect(sharedServer(disks(found, { storage: onServer("files") }))).toBeUndefined()
  })
})
