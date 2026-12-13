import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { choicesOf, watchOf, withWatch } from "@/model/component-watch"

const watch: Schemas.ReleaseWatch = {
  namespacesAt: "/watchNamespaces",
  allAt: "/rbac/clusterWide",
  all: false,
  namespaces: ["shop"],
  needed: ["ops", "shop"],
  leftOut: [],
  gone: [],
  projects: ["blog", "shop"],
  summary: "",
}

describe("watchOf", () => {
  test("reads the choice at the pointers", () => {
    expect(watchOf({ watchNamespaces: ["blog"], rbac: { clusterWide: true } }, watch)).toEqual({
      all: true,
      names: ["blog"],
    })
  })

  test("falls back to what the plan says when the layer sets nothing", () => {
    expect(watchOf({}, watch)).toEqual({ all: false, names: ["shop"] })
  })
})

describe("withWatch", () => {
  test("watching every namespace lists none and keeps other values", () => {
    const layer = withWatch({ rbac: { create: true }, image: "x" }, watch, true, ["shop"])
    expect(layer).toEqual({
      image: "x",
      rbac: { create: true, clusterWide: true },
      watchNamespaces: [],
    })
  })

  test("a list is sorted without repeats", () => {
    expect(withWatch({}, watch, false, ["shop", "blog", "shop"])).toEqual({
      rbac: { clusterWide: false },
      watchNamespaces: ["blog", "shop"],
    })
  })

  test("a chart without an all value gets only the list", () => {
    expect(withWatch({}, { ...watch, allAt: undefined }, false, ["blog"])).toEqual({
      watchNamespaces: ["blog"],
    })
  })
})

test("choicesOf offers the projects and the other namespaces the list or the plan names", () => {
  expect(choicesOf(watch, ["shop", "kube-public"])).toEqual({
    projects: ["blog", "shop"],
    others: ["kube-public", "ops"],
  })
})
