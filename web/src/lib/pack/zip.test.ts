import { describe, expect, test } from "bun:test"
import { zipSync, strToU8, type Zippable } from "fflate"

import { linkStaysInside, pack } from "@/lib/pack/pack"
import { filesOfZip } from "@/lib/pack/zip"
import { readTar } from "@/test/tar"

const unix = (mode: number) => ({ os: 3, attrs: mode << 16 })

const zipOf = (entries: Record<string, [string, number?]>): Blob => {
  const files: Zippable = {}
  for (const [path, [text, mode]] of Object.entries(entries))
    files[path] = [strToU8(text), mode === undefined ? {} : unix(mode)]
  return new Blob([zipSync(files) as Uint8Array<ArrayBuffer>])
}

const FILE = 0o100000
const LINK = 0o120000

describe("a zip's modes and links", () => {
  test("execute bits and symbolic links survive the repack", async () => {
    const files = await filesOfZip(
      zipOf({
        "app/bin/run": ["echo", FILE | 0o755],
        "app/data.txt": ["x", FILE | 0o644],
        "app/current": ["bin/run", LINK | 0o777],
        "app/script": ["#!/bin/sh\n", FILE | 0o644],
      }),
    )
    const found = await readTar((await pack(files)).blob)
    const by = (name: string) => found.find((e) => e.path === name)
    expect(by("bin/run")?.mode).toBe(0o755)
    expect(by("data.txt")?.mode).toBe(0o644)
    expect(by("script")?.mode).toBe(0o644)
    expect(by("current")).toMatchObject({ type: "2", link: "bin/run" })
  })

  test("a zip without Unix modes still marks a shebang file executable", async () => {
    const files = await filesOfZip(zipOf({ "run.sh": ["#!/bin/sh\n"], "a.txt": ["x"] }))
    const found = await readTar((await pack(files)).blob)
    expect(found.find((e) => e.path === "run.sh")?.mode).toBe(0o755)
    expect(found.find((e) => e.path === "a.txt")?.mode).toBe(0o644)
  })

  test("a link survives in a zip whose names are not UTF-8", async () => {
    const bytes = new Uint8Array(
      await zipOf({ "x/l~nk": ["d", LINK | 0o777], "x/d": ["", FILE] }).arrayBuffer(),
    )
    const name = strToU8("l~nk")
    for (let at = 0; at + name.length <= bytes.length; at++)
      if (name.every((b, i) => bytes[at + i] === b)) bytes[at + 1] = 0x8e
    const files = await filesOfZip(new Blob([bytes]))
    expect(files.find((f) => f.path === "l\u008enk")).toMatchObject({ link: "d" })
  })

  test("a link target longer than a tar header holds survives", async () => {
    const target = `${"d/".repeat(60)}end`
    const files = await filesOfZip(zipOf({ "x/l": [target, LINK | 0o777], "x/d": ["", FILE] }))
    const found = await readTar((await pack(files)).blob)
    expect(found.find((e) => e.path === "l")?.link).toBe(target)
  })

  test.each([
    ["an absolute target", { l: ["/etc/passwd", LINK | 0o777] }],
    ["a climbing target", { "a/l": ["../../x", LINK | 0o777], "a/f": ["x", FILE] }],
    ["a file written through a link", { l: [".", LINK | 0o777], "l/x": ["x", FILE] }],
  ] as [string, Record<string, [string, number]>][])("%s is refused", async (_, entries) => {
    const files = await filesOfZip(zipOf({ top: ["", FILE], ...entries }))
    await expect(pack(files)).rejects.toMatchObject({ reason: "link" })
  })

  test("a link that an ignore file leaves out does not stop the packing", async () => {
    const files = await filesOfZip(
      zipOf({
        ".gitignore": [".venv\n", FILE],
        ".venv/bin/python": ["/usr/bin/python3", LINK | 0o777],
        "app.py": ["", FILE],
      }),
    )
    expect((await pack(files)).paths).toEqual([".gitignore", "app.py"])
  })
})

describe("a zip's paths", () => {
  test("a dot in a path does not hide the depth of a link", async () => {
    const zip = zipOf({ "app/./l": ["../outside", LINK | 0o777], "app/file": ["x", FILE] })
    await expect(pack(await filesOfZip(zip))).rejects.toMatchObject({ reason: "link" })
  })
})

describe("linkStaysInside", () => {
  test("follows Zeabur Builder's rule", () => {
    expect(linkStaysInside("src/main.js", "index.js")).toBe(true)
    expect(linkStaysInside("src/pkg.json", "../package.json")).toBe(true)
    expect(linkStaysInside("a", "../x")).toBe(false)
    expect(linkStaysInside("a/l", "b/../../x")).toBe(false)
    expect(linkStaysInside("l", "/etc")).toBe(false)
    expect(linkStaysInside("l", "")).toBe(false)
  })
})
