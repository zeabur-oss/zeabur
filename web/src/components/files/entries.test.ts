import { describe, expect, test } from "bun:test"

import type { Listed } from "@/api/file-pages"
import {
  badName,
  freeName,
  goingTo,
  idOf,
  sorted,
  stemOf,
  toLineFeeds,
  withLineEndsOf,
} from "@/components/files/entries"
import { nameOf } from "@/api/paths"

const entry = (path: string, more: Partial<Listed> = {}): Listed => ({
  path,
  name: nameOf(path),
  folder: false,
  opens: true,
  ...more,
})
const namesOf = (entries: Listed[]) => entries.map((e) => e.name)

test("folders come first whatever the column, and numbers in names count as numbers", () => {
  const all = [
    entry("/b10", { size: 1 }),
    entry("/b9", { size: 3 }),
    entry("/z", { folder: true }),
    entry("/a", { folder: true }),
  ]
  expect(namesOf(sorted(all, { by: "name", down: false }))).toEqual(["a", "z", "b9", "b10"])
  expect(namesOf(sorted(all, { by: "name", down: true }))).toEqual(["z", "a", "b10", "b9"])
  expect(namesOf(sorted(all, { by: "size", down: true }))).toEqual(["a", "z", "b9", "b10"])
})

describe("a name beside one that is taken", () => {
  const free = (name: string, folder: boolean, ...taken: string[]) =>
    freeName(name, folder, (n) => Promise.resolve(taken.includes(n)))

  test("keeps its extension and takes the first free number", async () => {
    expect(await free("a.txt", false)).toBe("a.txt")
    expect(await free("a.txt", false, "a.txt", "a-2.txt")).toBe("a-3.txt")
    expect(await free("v1.2", true, "v1.2")).toBe("v1.2-2")
    expect(await free(".env", false, ".env")).toBe(".env-2")
  })
})

test("the stem of a name is what a rename selects", () => {
  expect(stemOf("archive.tar.gz", false)).toBe("archive.tar")
  expect(stemOf(".env", false)).toBe(".env")
  expect(stemOf("my.folder", true)).toBe("my.folder")
})

test("a name is one path segment", () => {
  expect(badName("a/b")).toBe("slash")
  expect(badName("..")).toBe("reserved")
  expect(badName("..a")).toBeUndefined()
})

test("a folder does not go into itself, and a move to the same folder is none", () => {
  const folder = entry("/app/src", { folder: true })
  const file = entry("/app/a.txt")
  expect(goingTo([folder, file], "/app/src/lib", { moving: true })).toEqual([file])
  expect(goingTo([folder, file], "/app", { moving: true })).toEqual([])
  expect(goingTo([folder, file], "/app", { moving: false })).toEqual([folder, file])
})

test("an object goes into the folder of its own name", () => {
  const object = entry("/logs")
  expect(goingTo([object], "/logs", { moving: true })).toEqual([object])
})

test("what is inside a chosen folder goes with it", () => {
  const folder = entry("/app/src", { folder: true })
  const inside = entry("/app/src/lib/a.ts")
  const beside = entry("/app/src.txt")
  expect(goingTo([folder, inside, beside], "/tmp", { moving: true })).toEqual([folder, beside])
  const object = entry("/app/src")
  expect(goingTo([folder, object], "/tmp", { moving: true })).toEqual([folder, object])
})

test("an edited file keeps its line ends", () => {
  const original = "a\r\nb\r\n"
  const typed = `${toLineFeeds(original)}c\n`
  expect(withLineEndsOf(original, typed)).toBe("a\r\nb\r\nc\r\n")
  expect(withLineEndsOf("a\n", "a\nb\n")).toBe("a\nb\n")
})

test("an object and a folder at one path are two rows", () => {
  expect(idOf(entry("/logs"))).not.toBe(idOf(entry("/logs", { folder: true })))
})
