import { expect, test } from "bun:test"
import { visibleKinds, objectRows } from "@/model/object-kinds"
import { objectKind, objectSummary } from "@/test/fixtures"

test("pinned kinds stay first even when empty and generated kinds are hidden", () => {
  const pinned = objectKind({ generated: true })
  const other = objectKind({ kind: "ConfigMap", resource: "configmaps", items: [objectSummary()] })
  const kinds = [other, pinned]
  const filters = { empty: false, generated: false }
  expect(visibleKinds(kinds, [], new Map(), filters)).toEqual([other])
  expect(visibleKinds(kinds, ["core/secrets"], new Map(), filters)).toEqual([pinned, other])
})

test("a localized kind match includes all items, even an empty list", () => {
  const nameOf = () => "Credentials"
  const first = objectSummary({ name: "Shop" })
  const kind = objectKind({ items: [first, objectSummary()] })

  const rows = (needle: string, item = kind) =>
    objectRows([item], needle, nameOf, new Set(), new Map())
  expect(rows("shop")).toMatchObject([
    { type: "kind", count: 1 },
    { type: "object", object: first },
  ])
  expect(rows("cred")).toMatchObject([
    { type: "kind", count: 2 },
    { type: "object" },
    { type: "object" },
  ])
  expect(rows("cred", objectKind())).toMatchObject([{ type: "kind", count: 0 }])
  expect(rows("absent")).toEqual([])
})
