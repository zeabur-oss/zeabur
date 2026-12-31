import { describe, expect, test } from "bun:test"

import {
  allowedAt,
  canKeep,
  keyOf,
  outOfReach,
  packs,
  sourceOf,
  startFolder,
  type Files,
  type Mount,
} from "@/components/pod-files/file-paths"

const mount = (path: string, more: Partial<Mount> = {}): Mount => ({
  path,
  kind: "image",
  readOnly: false,
  file: false,
  ...more,
})

const files = (more: Partial<Files> = {}): Files => ({
  pod: "web-1",
  container: "web",
  mounts: [mount("/data", { kind: "claim", object: "uploads" }), mount("/")],
  reader: { kind: "container" },
  limits: { entries: 1000, transfer: 100, preview: 10 },
  ...more,
})

describe("where the files open", () => {
  test("a service opens where its program starts, a database at its disk", () => {
    expect(startFolder(files({ workingDir: "/app" }), false)).toBe("/app")
    expect(startFolder(files({ workingDir: "/app" }), true)).toBe("/data")
    expect(startFolder(files({ workingDir: "/app", mounts: [mount("/")] }), true)).toBe("/app")
    expect(startFolder(files(), false)).toBe("/")
  })

  test("a debug container reaches a single file mounted in an image folder", () => {
    const debug = files({
      mounts: [mount("/app/config.yaml", { kind: "configMap", file: true }), mount("/")],
      reader: { kind: "debugContainer", via: "debug-1" },
    })
    expect(outOfReach(debug, "/app/config.yaml")).toBe(false)
    expect(outOfReach(debug, "/app")).toBe(true)
    expect(outOfReach({ ...debug, reader: { kind: "container" } }, "/app")).toBe(false)
  })

  test("a debug container opens only folders on mounts it shares", () => {
    const debug = files({
      mounts: [
        mount("/cache", { kind: "claim", subPath: "temp" }),
        mount("/data", { kind: "claim" }),
        mount("/data/uploads", { kind: "claim", subPath: "incoming" }),
        mount("/"),
      ],
      reader: { kind: "debugContainer", via: "debug-1" },
    })
    expect(startFolder(debug, false)).toBe("/data")
    expect(outOfReach(debug, "/data/uploads/photo")).toBe(true)
    expect(packs(debug, "/data/uploads")).toBe(false)
    expect(outOfReach(debug, "/data/other")).toBe(false)
    expect([...allowedAt(debug, { path: "/data/uploads/photo", folder: false })]).toEqual([])
    expect(outOfReach({ ...debug, reader: { kind: "container" } }, "/data/uploads")).toBe(false)
  })

  test("through a debug container the files open at a volume", () => {
    const debug = files({ workingDir: "/app", reader: { kind: "debugContainer", via: "debug-1" } })
    expect(startFolder(debug, false)).toBe("/data")
  })
})

test("only an image or scratch space offers to keep a file", () => {
  expect(canKeep(mount("/"))).toBe(true)
  expect(canKeep(mount("/tmp", { kind: "emptyDir" }))).toBe(true)
  for (const kind of ["claim", "configMap", "secret", "other"] as const)
    expect(canKeep(mount("/data", { kind }))).toBe(false)
  expect(canKeep(undefined)).toBe(false)
})

test("a file of a ConfigMap is one of its keys", () => {
  const folder = mount("/app/config", { kind: "configMap", object: "web-files" })
  const single = mount("/app/flags.json", { kind: "configMap", object: "web", subPath: "flags" })
  expect(sourceOf(folder)).toEqual({ kind: "ConfigMap", name: "web-files" })
  expect(keyOf(folder, "/app/config/app.yaml")).toBe("app.yaml")
  expect(keyOf(single, "/app/flags.json")).toBe("flags")
  const renamed = { ...folder, items: { "app.yaml": "actual" } }
  expect(keyOf(renamed, "/app/config/app.yaml")).toBe("actual")
  expect(keyOf(renamed, "/app/config/actual")).toBeUndefined()
  expect(sourceOf(mount("/run/token", { kind: "secret" }))).toBeUndefined()
})

const actions = (at: Files, path: string, folder = false) => [...allowedAt(at, { path, folder })]

test("a file is saved in place, unless its mount is read-only or is the file itself", () => {
  const at = files({
    mounts: [
      mount("/data", { kind: "claim" }),
      mount("/keys", { kind: "claim", readOnly: true }),
      mount("/data/settings.ini", { kind: "claim", file: true }),
      mount("/"),
    ],
  })
  expect(actions(at, "/data/notes.txt")).toContain("edit")
  expect(actions(at, "/keys/notes.txt")).not.toContain("edit")
  expect(actions(at, "/data/settings.ini")).not.toContain("edit")
})

test("a mount, and a folder that holds one, stay where they are", () => {
  const at = files({ mounts: [mount("/app/config", { kind: "configMap" }), mount("/")] })
  for (const path of ["/", "/app", "/app/config"]) {
    expect(actions(at, path, true)).not.toContain("move")
    expect(actions(at, path, true)).not.toContain("delete")
  }
  expect(actions(at, "/app", true)).toContain("add")
  expect(actions(at, "/app/public", true)).toContain("move")
  expect(packs(at, "/app")).toBe(false)
  expect(packs(at, "/app/public")).toBe(true)
})

test("a secret's file is neither copied nor shown without opening it", () => {
  const at = files({
    mounts: [mount("/run/keys", { kind: "secret", readOnly: true }), mount("/")],
  })
  expect(actions(at, "/run/keys/tls.key")).toEqual([])
  expect(packs(at, "/run/keys")).toBe(false)
})
