import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { fixForm } from "@/model/fixes"
import { gap } from "@/test/fixtures"

const form = (fix: Schemas.Fix) => fixForm(gap({ fix }), "shop")

describe("fixForm", () => {
  test("a project that limits no connections opens that setting", () => {
    expect(form({ type: "limitConnections" })).toMatchObject({
      label: "gap.openSettings",
      link: { params: { project: "shop" }, hash: "connections" },
    })
  })

  test("a blocked connection opens the networking of the service whose rules block it", () => {
    const api = { kind: "Deployment", name: "api" } as const
    const fix = { type: "allowConnection", from: "a", to: "b", workload: api } as const
    expect(form(fix)?.link).toMatchObject({
      params: { kind: "Deployment", name: "api" },
      search: { tab: "networking" },
    })
  })

  test("a database without backups opens its backups", () => {
    expect(form({ type: "backUpDatabase", database: "main" })?.link).toMatchObject({
      params: { project: "shop", engine: "postgresql", name: "main" },
      search: { tab: "backups" },
    })
  })

  test("a volume without backups opens the storage of the workload the server names", () => {
    const db = { kind: "StatefulSet", name: "db" } as const
    expect(form({ type: "backUpVolume", claim: "data-db-0", workload: db })).toMatchObject({
      label: "gap.setUpBackups",
      link: { params: { kind: "StatefulSet", name: "db" }, hash: "storage" },
    })
    expect(form({ type: "backUpVolume", claim: "other" })).toBe(undefined)
  })
})
