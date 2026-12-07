import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { rowCells } from "@/routes/project/other-resources"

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
