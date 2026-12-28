import { forAll } from "@/test/property"
import { describe, expect, test } from "bun:test"

import type { Listed } from "@/api/file-pages"
import {
  badName,
  freeName,
  goingTo,
  idOf,
  placed,
  sorted,
  stemOf,
  toLineFeeds,
  withLineEndsOf,
} from "@/components/files/entries"
import { canDrop } from "@/components/files/use-dropping"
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

test.each([
  ["a changed line", "a\r\nb\nc\r\nd\n", "a\nb\nX\nd\n", "a\r\nb\nX\r\nd\n"],
  ["a new line ends as the one before it", "a\r\nb\nc\n", "a\nnew\nb\nc\n", "a\r\nnew\r\nb\nc\n"],
  ["a new first line", "a\nb\r\n", "new\na\nb\n", "new\na\nb\r\n"],
  ["a removed line", "a\r\nb\nc\r\n", "a\nc\n", "a\r\nc\r\n"],
  ["no line end at the end", "a\r\nb\nc", "a\nb\ncd", "a\r\nb\ncd"],
  ["the last line end removed", "a\r\nb\n", "a\nb", "a\r\nb"],
  ["everything removed", "a\r\nb\n", "", ""],
  ["the end of the file removed", "a\nb\r\n", "a", "a"],
  ["the end removed, with the ends the other way", "a\r\nb\n", "a", "a"],
  ["each of several changed lines", "a\r\nb\nc\r\n", "A\nB\nc\n", "A\r\nB\nc\r\n"],
  ["fewer lines than were replaced", "a\r\nb\nc\r\nd\n", "X\nd\n", "X\r\nd\n"],
])("a file with both line ends: %s", (_, original, typed, saved) => {
  expect(withLineEndsOf(original, typed)).toBe(saved)
})

test("whatever is typed, only line ends differ from it, and an unchanged file is as it was", () => {
  forAll((random) => {
    const lines = () => random.list(8, () => random.pick(["a", "b", "c", "", "  - x"]))
    const original = lines()
      .map((line) => line + random.pick(["\n", "\r\n"]))
      .join("")
      .concat(random.pick(["", "end"]))
    const typed = lines().join("\n")
    expect(toLineFeeds(withLineEndsOf(original, typed))).toBe(typed)
    expect(withLineEndsOf(original, toLineFeeds(original))).toBe(original)
  })
})

test("two edits far apart in a long file leave the lines between them alone", () => {
  const lines = Array.from({ length: 20_000 }, (_, i) => (i % 3 ? `line ${i}` : ""))
  const file = (all: string[]) => all.map((l, i) => l + (i % 2 ? "\r\n" : "\n")).join("")
  const edited = lines.with(1, "first").with(-2, "last")
  expect(withLineEndsOf(file(lines), edited.map((l) => `${l}\n`).join(""))).toBe(file(edited))
})

test("an object and a folder at one path are two rows", () => {
  expect(idOf(entry("/logs"))).not.toBe(idOf(entry("/logs", { folder: true })))
})

describe("where things go in a folder", () => {
  const there: Record<string, "file" | "folder"> = { "a.txt": "file", data: "folder" }
  const going = async (names: string[], answer: "skip" | "both" | "replace", own = false) => {
    const places = placed(
      names,
      "/c",
      async (name) => there[name],
      answer,
      (name) => ({
        name,
        folder: false,
        own,
      }),
    )
    const all: [string, boolean][] = []
    for await (const { to, replace } of places) all.push([to, replace])
    return all
  }

  test("two things of one name never replace each other", async () => {
    expect(await going(["a.txt", "a.txt"], "replace")).toEqual([
      ["/c/a.txt", true],
      ["/c/a-2.txt", false],
    ])
    expect(await going(["a.txt", "a-2.txt"], "both")).toEqual([
      ["/c/a-2.txt", false],
      ["/c/a-2-2.txt", false],
    ])
    expect(await going(["b", "b"], "skip")).toEqual([
      ["/c/b", false],
      ["/c/b-2", false],
    ])
  })

  test("a folder is never replaced", async () => {
    expect(await going(["data"], "replace")).toEqual([["/c/data-2", false]])
  })

  test("what is copied in its own folder gets a free name", async () => {
    expect(await going(["a.txt"], "skip", true)).toEqual([["/c/a-2.txt", false]])
  })
})

test("a move needs a new parent outside every dragged folder", () => {
  const folder = entry("/app/src", { folder: true })
  const local = entry("/app/file")
  const other = entry("/tmp/other")
  expect(canDrop([folder, local], "/app")).toBe(false)
  expect(canDrop([folder, other], "/app/src")).toBe(false)
  expect(canDrop([folder, other], "/app/src/sub")).toBe(false)
  expect(canDrop([folder, other], "/app/src2")).toBe(true)
  expect(canDrop([local, other], "/app")).toBe(true)
})
