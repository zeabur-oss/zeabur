import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { clusterDisks, sameDisk } from "@/model/cluster-disks"
import { withoutPod } from "@/model/project-disks"
import * as fx from "@/test/fixtures"

const origin = fx.mount().origin

const local: Schemas.StorageClassView = {
  name: "local-path",
  provisioner: "rancher.io/local-path",
  kind: "local",
  default: true,
  allowExpansion: false,
  ignoresSize: true,
  reclaimPolicy: "Delete",
  origin,
}

const row = (claim: string, more: Partial<Schemas.ClusterDisk> = {}): Schemas.ClusterDisk => ({
  namespace: "shop",
  title: "Shop",
  project: true,
  usedBy: { type: "other" },
  claims: [claim],
  storage: [{ claim, origin, owned: false, mounted: false }],
  usage: [],
  ...more,
})

const service = (name: string): Schemas.DiskUse => ({
  type: "service",
  users: [{ kind: "Deployment", name }],
  mountPath: "/data",
})

const names = (rows: Schemas.ClusterDisk[]) => clusterDisks(rows, []).map((d) => d.disk.claims[0])

describe("the disks of the cluster", () => {
  test("come before those of cluster components, the ones without a Pod last among them", () => {
    const found = names([
      row("metrics", { project: false, title: undefined, usedBy: { type: "other" } }),
      row("old"),
      row("web", { usedBy: service("web") }),
    ])
    expect(found).toEqual(["web", "old", "metrics"])
  })

  test("have no Pod only when none mounts one that has no known user, and not for a component", () => {
    const loose = (mounted?: boolean) =>
      row("data", { storage: [{ claim: "data", origin, owned: false, mounted }] })
    const found = (rows: Schemas.ClusterDisk[]) => clusterDisks(rows, []).map(withoutPod)

    expect(found([loose(false)])).toEqual([true])
    expect(found([loose(true)])).toEqual([false])
    expect(found([loose()])).toEqual([false])
    expect(found([row("files", { usedBy: service("web") })])).toEqual([false])
    expect(found([row("metrics", { project: false })])).toEqual([false])
  })

  test("without a Pod have the time the server gives", () => {
    const unusedSince = "2026-12-03T08:00:00Z"
    const storage = [{ claim: "old", origin, owned: false, mounted: false, unusedSince }]
    expect(clusterDisks([row("old", { storage })], [])).toMatchObject([{ unusedSince }])
  })

  test("are where the class and a replica say while the volume was not read", () => {
    const [disk] = clusterDisks([row("web", { node: "vps-1", usedBy: service("web") })], [local])
    expect(disk?.disk.place).toEqual({ kind: "servers", servers: ["vps-1"] })
    expect(disk?.disk.unlimited).toBe(true)
  })

  test("a disk is found again in its project by its claims and its service", () => {
    const [web] = clusterDisks([row("data", { usedBy: service("web") })], [])
    const [api, same] = clusterDisks(
      [row("data", { usedBy: service("api") }), row("data", { usedBy: service("web") })],
      [],
    )
    expect(
      web &&
        sameDisk(
          [api, same].flatMap((d) => d ?? []),
          web,
        ),
    ).toBe(same)
  })
})
