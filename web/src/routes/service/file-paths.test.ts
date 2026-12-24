import { describe, expect, test } from "bun:test"

import {
  foldersOf,
  keyOf,
  outOfReach,
  savable,
  sourceOf,
  startFolder,
  toLineFeeds,
  withLineEndsOf,
  type Files,
  type Mount,
} from "@/routes/service/file-paths"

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

  test("through a debug container the image's own folder is out of reach", () => {
    const debug = files({ workingDir: "/app", reader: { kind: "debugContainer", via: "debug-1" } })
    expect(startFolder(debug, false)).toBe("/")
  })
})

test("a path leads through each of its folders", () => {
  expect(foldersOf("/")).toEqual([])
  expect(foldersOf("/app/public")).toEqual([
    { path: "/app", name: "app" },
    { path: "/app/public", name: "public" },
  ])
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

test("an edited file keeps its line ends", () => {
  const original = "a\r\nb\r\n"
  const typed = `${toLineFeeds(original)}c\n`
  expect(withLineEndsOf(original, typed)).toBe("a\r\nb\r\nc\r\n")
  expect(withLineEndsOf("a\n", "a\nb\n")).toBe("a\nb\n")
})

test("a file is saved in place, unless its mount is read-only or is the file itself", () => {
  expect(savable(mount("/data"))).toBe(true)
  expect(savable(mount("/data", { readOnly: true }))).toBe(false)
  expect(savable(mount("/data/settings.ini", { kind: "claim", file: true }))).toBe(false)
  expect(savable(undefined)).toBe(false)
})
