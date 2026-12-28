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
  fromEditor,
  isDos,
  toEditor,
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

// The files of Vim's Test_fileformats (src/testdir/test_fileformat.vim), read and written with
// 'fileformats' as "unix,dos". Vim also ends the last line; Zeabur leaves it as it is.
const unix = "unix\nunix\n"
const dos = "dos\r\ndos\r\n"
const mac = "mac\rmac\r"
test.each([
  ["unix", unix],
  ["dos", dos],
  ["mac", mac],
  ["no line end", "noeol"],
  ["unix, dos", unix + dos],
  ["unix, mac", unix + mac],
  ["dos, mac", dos + mac],
  ["mac, no line end", `${mac}noeol`],
  ["unix, dos, mac", unix + dos + mac],
])("a file that was not changed is written as it was read: %s", (_, file) => {
  expect(fromEditor(toEditor(file), isDos(file))).toBe(file)
})

test("whatever the line ends, a file that was not changed is written as it was read", () => {
  forAll((random) => {
    const file = random.list(8, () => random.pick(["a", "", "\n", "\r\n", "\r"])).join("")
    expect(fromEditor(toEditor(file), isDos(file))).toBe(file)
  })
})

test("a new line ends as every other line of the file", () => {
  expect(toEditor(dos)).toBe("dos\ndos\n")
  expect(fromEditor(`${toEditor(dos)}new\n`, isDos(dos))).toBe(`${dos}new\r\n`)
  expect(fromEditor(`${toEditor(unix)}new\n`, isDos(unix))).toBe(`${unix}new\n`)
})

test("an edit of a file with both line ends changes only what was typed", () => {
  expect(toEditor(unix + dos)).toBe(unix + dos)
  expect(fromEditor(`${unix}new\n${dos}`, isDos(unix + dos))).toBe(`${unix}new\n${dos}`)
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
