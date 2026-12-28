import { describe, expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import type { Schemas } from "@/api/client"
import {
  deleteHint,
  diskOf,
  onlyServer,
  placeOf,
  placeOptions,
  smallerClaims,
  isOn,
  survivesOne,
} from "@/model/disk"
import type { ProjectStorage, StorageClass } from "@/model/storage"
import { origin, service } from "@/test/fixtures"

type ClaimStorage = Schemas.ClaimStorage

const localPath: StorageClass = {
  origin: origin("StorageClass", "local-path"),
  name: "local-path",
  provisioner: "rancher.io/local-path",
  kind: "local",
  ignoresSize: true,
  default: true,
  allowExpansion: false,
  reclaimPolicy: "Delete",
}

const longhorn: StorageClass = {
  ...localPath,
  name: "longhorn",
  provisioner: "driver.longhorn.io",
  kind: "replicated",
  copies: 2,
  ignoresSize: false,
  default: false,
  allowExpansion: true,
}

const longhornLocal: StorageClass = { ...longhorn, name: "fast", kind: "local", copies: 1 }

const claim = (name: string, over: Partial<ClaimStorage> = {}): ClaimStorage => ({
  origin: origin("PersistentVolumeClaim", name),
  claim: name,
  owned: false,
  ...over,
})

const copied = (name: string, nodes: string[], ready = nodes.length): ClaimStorage =>
  claim(name, {
    storageClass: "longhorn",
    longhorn: {
      origin: origin("Volume", name),
      name,
      robustness: ready < 2 ? "degraded" : "healthy",
      replicas: 2,
      readyReplicas: ready,
      nodes,
    },
  })

const storage = (classes: StorageClass[], claims: ClaimStorage[] = []): ProjectStorage => ({
  id: "projects/shop/storage",
  classes: { items: classes },
  claims: { items: claims },
  newDiskSize: "1Gi",
  errors: [],
})

const mount = (claimName: string, over: Partial<Schemas.Mount> = {}): Schemas.Mount => ({
  name: "data",
  mountPath: "/data",
  kind: "PersistentVolumeClaim",
  category: "persistent",
  claimName,
  origin: origin("Deployment", "web"),
  ...over,
})

describe("where a disk's data is", () => {
  test("a disk with copies names the servers that hold them, and outlives one", () => {
    const place = placeOf([copied("web-data", ["vps-3", "vps-1"])], longhorn)
    expect(place).toEqual({
      kind: "copies",
      wanted: 2,
      ready: 2,
      spread: 2,
      servers: ["vps-1", "vps-3"],
      across: ["vps-1", "vps-3"],
    })
    expect(survivesOne(place)).toBe(true)
  })

  test("one usable copy of two does not outlive its server", () => {
    expect(survivesOne(placeOf([copied("web-data", ["vps-1"])], longhorn))).toBe(false)
  })

  test("two copies on one server are lost with it", () => {
    const place = placeOf([copied("web-data", ["vps-1"], 2)], longhorn)
    expect(survivesOne(place)).toBe(false)
  })

  test("replicas whose copies are on other servers name none for all", () => {
    const claims = [
      copied("data-db-0", ["vps-1", "vps-2"]),
      copied("data-db-1", ["vps-2", "vps-3"]),
    ]
    const place = placeOf(claims, longhorn)
    expect(place).toMatchObject({ kind: "copies", servers: [] })
    expect(isOn(place, "vps-1")).toBe(true)
    expect(isOn(place, "vps-4")).toBe(false)
  })

  test("the class alone says how many copies are wanted, not that the data outlives a server", () => {
    const place = placeOf([claim("web-data", { pinned: false })], longhorn)
    expect(place).toEqual({ kind: "copies", wanted: 2, servers: [], across: [] })
    expect(survivesOne(place)).toBeUndefined()
  })

  test("a disk on one server is lost with it", () => {
    const place = placeOf([claim("web-data", { pinned: true, node: "vps-1" })], localPath)
    expect(place).toEqual({ kind: "servers", servers: ["vps-1"] })
    expect(survivesOne(place)).toBe(false)
  })

  test("nothing is said of storage Zeabur does not know", () => {
    const place = placeOf([claim("web-data", { pinned: false })], undefined)
    expect(place).toEqual({ kind: "anywhere" })
    expect(survivesOne(place)).toBeUndefined()
  })
})

describe("the disk behind a mount", () => {
  test("is without a limit only when the server knows that its size is ignored", () => {
    const web = service()
    const known = claim("web-data", { ignoresSize: true, pinned: true, node: "vps-1" })
    const disk = diskOf(storage([localPath], [known]), web, mount("web-data"))
    expect(disk.unlimited).toBe(true)
    expect(onlyServer(disk.place)).toBe("vps-1")
    expect(diskOf(undefined, web, mount("web-data")).unlimited).toBe(false)
  })

  test("growing a StatefulSet's plain claim leaves a similarly named disk alone", () => {
    const db = service({ kind: "StatefulSet", name: "db" })
    const read = storage([longhorn], [claim("shared"), claim("shared-db-0")])
    const plain = mount("shared", { object: { kind: "PersistentVolumeClaim", name: "shared" } })
    expect(smallerClaims(read, diskOf(read, db, plain).claims, "20Gi")).toEqual(["shared"])
    const template = mount("shared", { name: "shared" })
    expect(smallerClaims(read, diskOf(read, db, template).claims, "20Gi")).toEqual(["shared-db-0"])
    expect(diskOf(storage([longhorn], [claim("shared")]), db, template).claims).toEqual([])
  })

  test("is one for each replica of a StatefulSet, and no other service's", () => {
    const db = service({ kind: "StatefulSet", name: "db" })
    const claims = ["data", "data-db-0", "data-db-1", "data-db-01", "data-db-extra-0"].map((name) =>
      claim(name),
    )
    const data = mount("data", { object: { kind: "PersistentVolumeClaim", name: "data-db-0" } })
    expect(diskOf(storage([localPath], claims), db, data).claims).toEqual([
      "data-db-0",
      "data-db-1",
    ])
  })
})

describe("the places a new disk can go", () => {
  test("are one for each kind of place, whatever the number of classes", () => {
    const options = placeOptions(storage([localPath, longhornLocal, longhorn]))
    expect(options.map((o) => [o.key, o.storageClass.name])).toEqual([
      ["copies:2", "longhorn"],
      ["one", "local-path"],
    ])
  })

  test("leave out a class whose disks someone has to make by hand", () => {
    const byHand = {
      ...localPath,
      name: "manual",
      default: false,
      provisioner: "kubernetes.io/no-provisioner",
    }
    expect(placeOptions(storage([longhorn, byHand])).map((o) => o.key)).toEqual(["copies:2"])
  })
})

test("a larger size goes to every replica's disk that is still smaller", () => {
  const read = storage(
    [longhorn],
    [claim("data-db-0", { capacity: "10Gi" }), claim("data-db-1", { capacity: "20Gi" })],
  )
  expect(smallerClaims(read, ["data-db-0", "data-db-1"], "20Gi")).toEqual(["data-db-0"])
  const growing = claim("data-db-1", { capacity: "10Gi", requested: "20Gi" })
  const half = storage([longhorn], [claim("data-db-0", { capacity: "10Gi" }), growing])
  expect(smallerClaims(half, ["data-db-0", "data-db-1"], "20Gi")).toEqual(["data-db-0"])
  expect(smallerClaims(undefined, ["data-db-0"], "20Gi")).toEqual(["data-db-0"])
})

test("a storage class gives a default, not a promise about the bound volume", () => {
  const t = translator(en)
  expect(deleteHint(t, "Retain")).toContain("keeps files by default")
  expect(deleteHint(t, "Delete")).toContain("deletes files by default")
  expect(deleteHint(t, undefined)).toContain("reclaim policy")
})
