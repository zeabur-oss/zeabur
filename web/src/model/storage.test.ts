import { describe, expect, test } from "bun:test"

import { databaseClass, newDiskClass } from "@/model/disk"
import {
  canGrow,
  chosenClass,
  classNamed,
  copiesOf,
  lacksClass,
  offeredClasses,
  placementOf,
  type ProjectStorage,
  type StorageClass,
} from "@/model/storage"

const origin = (name: string) => ({ apiVersion: "storage.k8s.io/v1", kind: "StorageClass", name })

const localPath: StorageClass = {
  origin: origin("local-path"),
  name: "local-path",
  provisioner: "rancher.io/local-path",
  kind: "local",
  default: true,
  allowExpansion: false,
  reclaimPolicy: "Delete",
  ignoresSize: true,
}

const longhorn: StorageClass = {
  origin: origin("longhorn"),
  name: "longhorn",
  provisioner: "driver.longhorn.io",
  kind: "replicated",
  default: false,
  allowExpansion: true,
  reclaimPolicy: "Delete",
  ignoresSize: false,
}

const longhornLocal: StorageClass = {
  ...longhorn,
  origin: origin("longhorn-local"),
  name: "longhorn-local",
  kind: "local",
}

const storage: ProjectStorage = {
  id: "projects/shop/storage",
  classes: { items: [longhorn, localPath] },
  claims: { items: [] },
  newDiskSize: "1Gi",
  errors: [],
}

const refused: ProjectStorage = {
  ...storage,
  classes: {
    error: {
      code: 403,
      reason: "Forbidden",
      message: "forbidden",
      details: { kind: "storageclasses", group: "storage.k8s.io" },
    },
  },
}

const claim = { owned: false, origin: origin("data"), claim: "data", storageClass: "local-path" }

describe("classes", () => {
  test("a claim that names no class is on the default", () => {
    expect(classNamed(storage, undefined)?.name).toBe("local-path")
    expect(classNamed(storage, "longhorn")?.name).toBe("longhorn")
  })

  test("growth follows the claim's own class and is unknown when classes are refused", () => {
    expect(canGrow(storage, "local-path")).toBe(false)
    expect(canGrow(storage, "longhorn")).toBe(true)
    expect(canGrow(storage, null)).toBe(false)
    expect(canGrow(refused, "longhorn")).toBeUndefined()
  })

  test("the picker offers the default first and sends no class for it", () => {
    expect(offeredClasses(storage).map((c) => c.name)).toEqual(["local-path", "longhorn"])
    expect(chosenClass(storage, "local-path")).toBeUndefined()
    expect(chosenClass(storage, "longhorn")).toBe("longhorn")
    expect(chosenClass(refused, undefined)).toBeUndefined()
  })
})

test("a class has to be named only when the cluster is known to have no default", () => {
  const noDefault = { ...storage, classes: { items: [longhorn] } }
  expect(lacksClass(noDefault, undefined)).toBe(true)
  expect(lacksClass(noDefault, "longhorn")).toBe(false)
  expect(lacksClass(storage, undefined)).toBe(false)
  expect(lacksClass(refused, undefined)).toBe(false)
  expect(lacksClass(undefined, undefined)).toBe(false)
})

describe("a new database's class", () => {
  const withLonghorn = { ...storage, classes: { items: [longhorn, longhornLocal, localPath] } }
  const longhornDefault = {
    ...storage,
    classes: {
      items: [
        { ...longhorn, default: true },
        { ...localPath, default: false },
      ],
    },
  }

  test("two or more instances go on a local class, one that can grow first", () => {
    expect(databaseClass(withLonghorn, 3)).toBe("longhorn-local")
    expect(databaseClass(longhornDefault, 2)).toBe("local-path")
  })

  test("a default that is the local class is sent as no class", () => {
    expect(databaseClass(storage, 3)).toBeUndefined()
  })

  test("one instance goes where its disk is copied, as any new disk does", () => {
    expect(databaseClass(withLonghorn, 1)).toBe("longhorn")
    expect(newDiskClass(withLonghorn, 3)).toBe("longhorn")
    expect(newDiskClass(longhornDefault, 3)).toBeUndefined()
    expect(newDiskClass(withLonghorn, 1)).toBeUndefined()
    expect(newDiskClass(refused)).toBeUndefined()
  })

  test("a cluster with no local class keeps the default", () => {
    const items = [{ ...longhorn, default: true }]
    const onlyLonghorn = { ...storage, classes: { items } }
    expect(databaseClass(onlyLonghorn, 3)).toBeUndefined()
    const staticLocal = { ...localPath, name: "disks", provisioner: "kubernetes.io/no-provisioner" }
    const withStatic = {
      ...onlyLonghorn,
      classes: { items: [...items, { ...staticLocal, default: false }] },
    }
    expect(databaseClass(withStatic, 3)).toBeUndefined()
    expect(databaseClass(refused, 3)).toBeUndefined()
  })
})

describe("placement", () => {
  test("a pinned volume names its node, a Longhorn one moves", () => {
    expect(placementOf({ ...claim, pinned: true, node: "vps-3" }, localPath)).toEqual({
      kind: "node",
      node: "vps-3",
    })
    expect(placementOf({ ...claim, pinned: false }, longhorn)).toEqual({ kind: "moves" })
  })

  test("a local Longhorn volume stays on its replica's node", () => {
    const local = { ...claim, storageClass: "longhorn-local", volume: "pvc-1", pinned: false }
    expect(placementOf(local, longhornLocal, "vps-2")).toEqual({ kind: "node", node: "vps-2" })
    expect(placementOf(local, longhornLocal)).toEqual({ kind: "pinned" })
  })

  test("without its volume, a local claim is placed by its replica or by first use", () => {
    expect(placementOf({ ...claim, volume: "pvc-1" }, localPath, "vps-2")).toEqual({
      kind: "node",
      node: "vps-2",
    })
    expect(placementOf({ ...claim, volume: "pvc-1" }, localPath)).toEqual({ kind: "pinned" })
    expect(placementOf(claim, localPath)).toEqual({ kind: "firstUse" })
    expect(placementOf(claim, undefined)).toBeUndefined()
  })
})

describe("copies", () => {
  const volume = {
    origin: { apiVersion: "longhorn.io/v1beta2", kind: "Volume", name: "pvc-1" },
    name: "pvc-1",
    robustness: "degraded" as const,
    replicas: 3,
    readyReplicas: 2,
  }

  test("a Longhorn volume gives its usable copies and the copies it asks for", () => {
    expect(copiesOf({ ...claim, longhorn: volume })).toEqual({ ready: 2, wanted: 3 })
  })

  test("a claim off Longhorn, or one Longhorn does not know, gives none", () => {
    expect(copiesOf(claim)).toBeUndefined()
    expect(copiesOf({ ...claim, longhorn: { ...volume, robustness: "unknown" } })).toBeUndefined()
  })
})
