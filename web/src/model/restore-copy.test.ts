import { describe, expect, test } from "bun:test"

import { afterRestore, restoreChoices, restoreEntry, restoreProblem } from "@/model/restore-copy"

describe("choosing what to restore", () => {
  const projects = [
    { name: "shop", adopted: true },
    { name: "blog", adopted: true },
    { name: "kube-system", adopted: true, system: true },
    { name: "loose" },
  ]

  test("a backup of named projects offers those, even ones that are gone", () => {
    expect(restoreChoices(["wiki", "blog"], projects)).toEqual(["blog", "wiki"])
  })

  test("a backup of the whole cluster offers the projects Zeabur manages", () => {
    expect(restoreChoices([], projects)).toEqual(["blog", "shop"])
  })

  test("a backup of the whole cluster also offers the deleted projects it holds", () => {
    expect(restoreChoices([], projects, ["wiki", "blog"])).toEqual(["blog", "shop", "wiki"])
  })

  test.each([
    ["every project it names exists", ["shop", "blog"], "copy"],
    ["every project it names is gone", ["wiki"], "sameName"],
    ["some exist and some are gone", ["shop", "wiki"], "choose"],
    ["it names none: the whole cluster", [], "choose"],
  ] as const)("the restore button follows the backup when %s", (_, named, entry) => {
    expect(restoreEntry(named, projects)).toBe(entry)
  })

  test("a project that still exists needs a new name nobody uses", () => {
    expect(restoreProblem("", "", projects)).toBe("restoreNone")
    expect(restoreProblem("blog", "blog", projects)).toBe("intoTaken")
    expect(restoreProblem("blog", "shop", projects)).toBe("intoTaken")
    expect(restoreProblem("blog", "", projects)).toBe("intoTaken")
    expect(restoreProblem("blog", "blog-restored", projects)).toBeUndefined()
  })

  test("a project that is gone restores under its own name", () => {
    expect(restoreProblem("wiki", "", projects)).toBeUndefined()
  })
})

describe("after a project restore", () => {
  const restore = (into?: string, resources: string[] = []) => ({
    name: "zeabur-1-20261025",
    backup: "zeabur-1",
    namespaces: ["blog"],
    into,
    resources,
  })

  test("a copy leaves the domains on the original", () => {
    expect(afterRestore(restore("blog-copy"))).toEqual({ copyOf: "blog" })
  })

  test("a project back under its own name can bring its domains back", () => {
    expect(afterRestore(restore())).toEqual({
      attach: { op: "attachDomains", backup: "zeabur-1", namespace: "blog" },
    })
  })

  test("a restore of only the domains is the last step and offers nothing more", () => {
    expect(afterRestore(restore("blog-copy", ["ingresses.networking.k8s.io"]))).toBeUndefined()
  })
})
