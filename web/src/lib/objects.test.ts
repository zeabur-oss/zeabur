import { describe, test, expect } from "bun:test"

import { objectKey, objectPlace, parseObjectKey } from "@/lib/objects"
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

// The server names each backup object; a row opens that object in its own namespace.
describe("objectPlace", () => {
  const link = (group: string, resource: string, namespace: string, name: string) => ({
    namespace,
    group,
    version: "v1",
    resource,
    name,
  })

  test("opens the object the server named, for K8up, Velero and CloudNativePG", () => {
    const cases = [
      [link("k8up.io", "backups", "shop", "run-1"), "shop", "k8up.io/v1/backups/run-1"],
      [link("velero.io", "schedules", "velero", "daily"), "velero", "velero.io/v1/schedules/daily"],
      [
        link("postgresql.cnpg.io", "backups", "shop", "db-1"),
        "shop",
        "postgresql.cnpg.io/v1/backups/db-1",
      ],
    ] as const
    for (const [address, project, object] of cases) {
      const place = objectPlace(address)
      expect(place).toEqual({ project, object })
      expect(parseObjectKey(place.object)).toEqual({
        group: address.group,
        version: address.version,
        resource: address.resource,
        name: address.name,
      })
    }
  })
})
