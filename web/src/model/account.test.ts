import { describe, expect, it } from "bun:test"

import {
  accessHasFilter,
  accessRows,
  filterAccess,
  projectName,
  type ProjectAccess,
} from "@/model/account"

const project = (
  name: string,
  role?: ProjectAccess["role"],
  displayName?: string,
): ProjectAccess => ({ name, role, displayName })

describe("account", () => {
  it("lists unreadable projects first, then by role and name, without those with no role", () => {
    const rows = accessRows([
      project("web", "viewer"),
      project("api", "admin"),
      project("legacy", "none", "Old site"),
      project("billing"),
      project("docs", "admin"),
    ])
    expect(rows.map((p) => p.name)).toEqual(["billing", "api", "docs", "web"])
  })

  it("has a filter once there are many projects", () => {
    expect(accessHasFilter(10)).toBe(false)
    expect(accessHasFilter(11)).toBe(true)
  })

  it("filters by name and shown name", () => {
    const projects = [project("shop-web", "admin", "Storefront"), project("api", "viewer")]
    expect(filterAccess(projects, "store").map((p) => p.name)).toEqual(["shop-web"])
    expect(filterAccess(projects, "SHOP web").map((p) => p.name)).toEqual(["shop-web"])
    expect(filterAccess(projects, "  ")).toStrictEqual(projects)
    expect(projectName(project("api", "viewer", " "))).toBe("api")
  })
})
