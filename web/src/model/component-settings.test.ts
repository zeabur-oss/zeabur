import { expect, test } from "bun:test"
import type { Schemas } from "@/api/client"
import { setInput, valueIn, fieldOf } from "@/model/component-settings"

const input: Schemas.TemplateInput = {
  name: "directory",
  required: false,
  schema: { type: "string" },
  description: "Directory",
}
const path = ["nodePathMap", "0", "paths", "0"]
const local: Schemas.ComponentRelease = {
  component: "local-path-provisioner",
  release: "local-path-provisioner",
  settingsVersion: null,
  inline: false,
  generated: [],
  write: false,
  problems: [],
  catalog: { nodePathMap: [{ node: "default", paths: ["/data"] }] },
  layer: {},
  patches: { directory: [{ path, value: "$value" }] },
}

test("editing one directory copies the catalog list and clearing restores the default", () => {
  const layer = setInput(local, { other: true }, input, "/disk")
  expect(layer).toEqual({ other: true, nodePathMap: [{ node: "default", paths: ["/disk"] }] })
  expect(valueIn(layer, path)).toBe("/disk")
  expect(setInput(local, layer, input, "")).toEqual({ other: true })
  expect(fieldOf([local], {}, input).fallback).toBe("/data")
})

test("clearing one directory keeps the paths and nodes added in YAML", () => {
  const second = { node: "worker", paths: ["/kept"] }
  const layer = { nodePathMap: [{ node: "default", paths: ["/disk", "/extra"] }, second] }
  expect(setInput(local, layer, input, "")).toEqual({
    nodePathMap: [{ node: "default", paths: ["/data", "/extra"] }, second],
  })
  expect(valueIn(layer, path)).toBe("/disk")
})

test("clearing projects clears the paired RBAC override and keeps hand-written values", () => {
  const projects: Schemas.TemplateInput = {
    ...input,
    name: "watchNamespaces",
    schema: { type: "array", items: { type: "string", format: "namespace" } },
  }
  const release = {
    ...local,
    catalog: { rbac: { clusterWide: true } },
    patches: {
      watchNamespaces: [
        { path: ["watchNamespaces"], value: "$value" },
        { path: ["rbac", "clusterWide"], value: false },
      ],
    },
  }
  const original = { rbac: { create: true }, other: true }
  const chosen = setInput(release, original, projects, '["shop"]')
  expect(chosen).toEqual({
    rbac: { create: true, clusterWide: false },
    other: true,
    watchNamespaces: ["shop"],
  })
  expect(setInput(release, chosen, projects, "[]")).toEqual(original)
  expect(setInput(release, chosen, projects, "")).toEqual(original)
})

test("clearing a nested override drops empty parents and keeps siblings", () => {
  const release = { ...local, patches: { directory: [{ path: ["a", "b", "c"], value: "$value" }] } }
  expect(setInput(release, { a: { b: { c: "old" }, other: 1 } }, input, "")).toEqual({
    a: { other: 1 },
  })
  expect(valueIn({}, ["a", "b"])).toBeUndefined()
})
