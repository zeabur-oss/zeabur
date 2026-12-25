import { describe, test, expect } from "bun:test"

import { deletionShown, objectKey, objectPlace, parseObjectKey } from "@/lib/objects"
import { forAll } from "@/test/property"

// `?object=` is a link anyone can share or bookmark: every address must come back from its key.
describe("objectKey", () => {
  test("reads back as the address it was made from, core group included", () => {
    forAll((random) => {
      const address = {
        group: random.pick(["", "apps", "networking.k8s.io", "cert-manager.io"]),
        version: random.pick(["v1", "v1beta1", "v2alpha3"]),
        resource: random.pick(["configmaps", "deployments", "certificates"]),
        name: random.pick(["api", "shop-config", "a.b-c", "x1"]),
      }
      const key = objectKey(address)
      expect(parseObjectKey(key)).toStrictEqual(address)
      expect(parseObjectKey(`projects/shop/objects/${key}`)).toStrictEqual(address)
    })
  })

  test("a key of another shape reads as no address", () => {
    for (const key of ["", "core/v1/configmaps", "core/v1/configmaps/a/b", "core//configmaps/a"])
      expect(parseObjectKey(key), key).toBe(undefined)
  })
})

// The server names each backup object by its ObjectReference; a row opens it in its own namespace.
describe("objectPlace", () => {
  test("opens the object the server named, by its kind", () => {
    const cases = [
      [
        { apiVersion: "k8up.io/v1", kind: "Backup", namespace: "shop", name: "run-1" },
        "shop",
        "k8up.io/v1/Backup/run-1",
      ],
      [
        { apiVersion: "velero.io/v1", kind: "Schedule", namespace: "velero", name: "daily" },
        "velero",
        "velero.io/v1/Schedule/daily",
      ],
      [
        { apiVersion: "v1", kind: "Pod", namespace: "shop", name: "web-1" },
        "shop",
        "core/v1/Pod/web-1",
      ],
    ] as const
    for (const [reference, project, object] of cases)
      expect(objectPlace(reference)).toEqual({ project, object })
  })

  test("a reference without its namespace or apiVersion opens nowhere", () => {
    expect(objectPlace({ kind: "Backup", namespace: "shop", name: "run-1" })).toBeUndefined()
    expect(objectPlace({ apiVersion: "k8up.io/v1", kind: "Backup", name: "run-1" })).toBeUndefined()
  })
})

test("deleting an object from its page names the version that was read", () => {
  const address = { group: "apps", version: "v1", resource: "deployments", name: "web" }
  const origin = { kind: "Deployment", name: "web", resourceVersion: "41" }
  expect(deletionShown(address, { origin })).toMatchObject({ resourceVersion: "41" })
})
