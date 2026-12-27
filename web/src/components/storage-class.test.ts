import { describe, expect, test } from "bun:test"

import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { StorageClassField } from "@/components/storage-class"
import type { ProjectStorage, StorageClass } from "@/model/storage"

const local: StorageClass = {
  origin: { apiVersion: "storage.k8s.io/v1", kind: "StorageClass", name: "local-path" },
  name: "local-path",
  provisioner: "rancher.io/local-path",
  kind: "local",
  default: true,
  allowExpansion: false,
  reclaimPolicy: "Delete",
  ignoresSize: true,
}

const kept: StorageClass = {
  ...local,
  origin: { ...local.origin, name: "kept" },
  name: "kept",
  default: false,
  reclaimPolicy: "Retain",
}

const storage: ProjectStorage = {
  id: "projects/shop/storage",
  classes: { items: [local, kept] },
  claims: { items: [] },
  newDiskSize: "1Gi",
  errors: [],
}

const field = (value: string | undefined, of = storage) =>
  renderToStaticMarkup(createElement(StorageClassField, { storage: of, value, onChange: () => {} }))

describe("Choosing where a new volume goes", () => {
  test("says whether its data stays after the volume is deleted", () => {
    expect(field("local-path")).toContain("Deleting the disk deletes its data.")
    expect(field("kept")).toContain("Data stays after the disk is deleted.")
  })

  test("without a default class there is still one to choose", () => {
    const only = { ...storage, classes: { items: [kept] } }
    expect(field(undefined, only)).toContain("Choose a storage class")
    expect(field(undefined, only)).toContain("The cluster has no default storage class.")
  })
})
