import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { placementQuery } from "@/api/queries/objects"
import { rootUnread } from "@/routes/objects/roots"
import { OtherResources, rowCells } from "@/routes/objects/other-resources"

const columns: Schemas.TableColumnDefinition[] = [
  { name: "Name", type: "string", format: "name", description: "", priority: 0 },
  { name: "Status", type: "string", format: "", description: "", priority: 0 },
]
const object = { name: "daily" } as Schemas.OtherResource["object"]

describe("rowCells", () => {
  test("shows the cells the server printed", () => {
    expect(rowCells({ object, cells: ["daily", "Ready"] }, columns)).toEqual(["daily", "Ready"])
  })

  test("an object with no table row keeps its name and blank columns", () => {
    expect(rowCells({ object, cells: [] }, columns)).toEqual(["daily", null])
  })

  test("a kind with no columns shows the name", () => {
    expect(rowCells({ object, cells: [] })).toEqual(["daily"])
  })
})

function renderEmpty(errors: Schemas.Status[]) {
  const client = new QueryClient()
  client.setQueryData(placementQuery("shop").queryKey, {
    objects: [],
    relations: [],
    columns: [],
    other: [],
    errors,
  })
  return renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client },
      createElement(OtherResources, { project: "shop", kinds: [], onOpen: () => undefined }),
    ),
  )
}

test("only a complete empty placement hides Other resources without a warning", () => {
  expect(renderEmpty([])).toBe("")
  const partial = renderEmpty([
    { code: 503, reason: "ServiceUnavailable", message: "Cannot reach kube-apiserver." },
  ])
  expect(partial).toContain("Cannot reach kube-apiserver.")
  expect(partial).toContain("Try again")
})

test("only a failed list of its own kind hides a built-in root, while a database also needs discovery", () => {
  const service = { group: "apps", kind: "Deployment", name: "web" }
  const database = { group: "postgresql.cnpg.io", kind: "Cluster", name: "orders" }
  const discovery = { code: 503, reason: "ServiceUnavailable", message: "No discovery" }
  const workloads = {
    code: 403,
    reason: "Forbidden",
    message: "Forbidden",
    details: { kind: "deployments", group: "apps" },
  }
  expect(rootUnread(workloads, service)).toBe(true)
  expect(rootUnread(workloads, database)).toBe(false)
  expect(rootUnread(discovery, service)).toBe(false)
  expect(rootUnread(discovery, database)).toBe(true)
  expect(
    rootUnread({ ...discovery, details: { kind: "widgets", group: "example.org" } }, database),
  ).toBe(false)
})
