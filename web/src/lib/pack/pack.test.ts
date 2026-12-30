import { describe, expect, test } from "bun:test"

import { pack, TooLarge } from "@/lib/pack/pack"
import { filesOfEntries, type SourceFile } from "@/lib/pack/source"
import { readTar } from "@/test/tar"

import trees from "../../../../fixtures/source-trees.json" with { type: "json" }

const file = (path: string, text = ""): SourceFile => ({ path, data: new Blob([text]) })

/** The entries of the archive as `ls -F` marks them. */
async function listed(blob: Blob, files: Case["files"]) {
  return (await readTar(blob)).map((entry) => {
    const { path, type, mode, link, text } = entry
    expect(entry.modified).toBe(modified)
    if (type === "5" && mode === 0o755) return `${path.replace(/\/$/, "")}/`
    if (type === "2" && mode === 0o777) return `${path} -> ${link}`
    expect({ path, type, text }).toEqual({ path, type: "0", text: files[path] ?? "" })
    if (mode !== 0o755) expect(mode).toBe(0o644)
    return mode === 0o755 ? `${path}*` : path
  })
}

interface Case {
  about: string
  files: Record<string, string | undefined>
  executable?: string[]
  links?: Record<string, string | undefined>
  /** What `zeaburctl up` packs, and the panel from a zip, which tells modes and links. */
  archive: string[]
  /** What the panel packs from a folder: a browser tells neither. */
  archiveOfPickedFolder?: string[]
}

// `crates/zeaburctl/src/pack.rs` runs the same cases.
const { modified, cases }: { modified: number; cases: Case[] } = trees

describe("a source tree packs as in zeaburctl up", () => {
  test.each(cases.map((c) => [c.about, c] as const))("%s", async (_, each) => {
    const { files, executable = [], links = {}, archive } = each
    const picked = Object.entries(files).map(([path, text]) => file(path, text))
    const zipped = [
      ...picked.map((f) => ({ ...f, executable: executable.includes(f.path) })),
      ...Object.entries(links).map(([path, link]) => ({ path, link, data: new Blob([]) })),
    ]
    expect(await listed((await pack(zipped)).blob, files)).toEqual(archive)
    expect(await listed((await pack(picked)).blob, files)).toEqual(
      each.archiveOfPickedFolder ?? archive,
    )
  })
})

describe("pack", () => {
  test("lists the paths it keeps, so only a Dockerfile that goes up is offered", async () => {
    const packed = await pack([
      file("Dockerfile", "FROM scratch"),
      file(".dockerignore", "Dockerfile\nindex.js\n"),
      file(".gitignore", "old\n"),
      file("old/Dockerfile", "FROM scratch"),
      file("index.js"),
    ])
    expect(packed.paths).toEqual(["Dockerfile", ".dockerignore", ".gitignore"])
  })

  const UTF16 = new Uint8Array([0xff, 0xfe, 0x73, 0, 0x65, 0, 0x63, 0])
  const unreadable = () => {
    const blob = new Blob(["secret.txt"])
    const refuse = () => Promise.reject(new DOMException("denied", "NotReadableError"))
    return Object.assign(blob, { arrayBuffer: refuse, text: refuse, slice: () => unreadable() })
  }

  test.each([".gitignore", ".dockerignore", "src/.gitignore"])(
    "%s that can't be read as UTF-8 text stops the packing and is named",
    async (path) => {
      const rest = [file("secret.txt"), file("src/a.ts")]
      const broken: SourceFile[] = [
        { path, data: new Blob([UTF16]) },
        { path, data: unreadable() },
        { path, data: new Blob([]), link: "shared-ignore" },
      ]
      for (const one of broken)
        await expect(pack([one, ...rest])).rejects.toMatchObject({ path, kind: "ignoreFile" })
    },
  )

  test("an ignore file that has no say doesn't stop the packing", async () => {
    const packed = await pack([
      file(".gitignore", "vendor/\n"),
      { path: "vendor/.gitignore", data: new Blob([UTF16]) },
      { path: "docs/.dockerignore", data: new Blob([UTF16]) },
      file("index.js"),
    ])
    expect(packed.paths).toEqual([".gitignore", "docs/.dockerignore", "index.js"])
  })

  test("an ignore file that can't be read counts only when a file in its folder stays", async () => {
    const folder = (exception: string) => [
      file(".dockerignore", `data\n${exception}\n`),
      { path: "data/.gitignore", data: new Blob([UTF16]) },
      file("data/a"),
      file("index.js"),
    ]
    expect((await pack(folder("!README.md"))).paths).toEqual([".dockerignore", "index.js"])
    await expect(pack(folder("!data/a"))).rejects.toMatchObject({ path: "data/.gitignore" })
  })

  test("a file that can't be read stops the packing and is named", async () => {
    await expect(pack([{ path: "src/a.ts", data: unreadable() }])).rejects.toMatchObject({
      path: "src/a.ts",
      kind: "entry",
    })
    const dropped = {
      isFile: true,
      fullPath: "/a.ts",
      file: (_: unknown, reject: (error: Error) => void) => reject(new Error("denied")),
    } as FileSystemFileEntry
    await expect(filesOfEntries([dropped])).rejects.toMatchObject({ path: "a.ts", kind: "entry" })
  })

  test("a folder past the unpacked limit says what is largest", async () => {
    const big = { path: "node_modules/big.bin", data: { size: 2 * 1024 ** 3 } as Blob }
    const error = await pack([big, file("src/a.ts", "x")]).catch((e: unknown) => e)
    expect(error).toBeInstanceOf(TooLarge)
    expect((error as TooLarge).largest[0]?.name).toBe("node_modules")
  })
})

describe("inspectTarGz", () => {
  test("an archive goes up as it is, counted by its files", async () => {
    const { inspectTarGz } = await import("@/lib/pack/targz")
    const made = await pack([file("a.txt", "one"), file("src/b.txt", "three")])
    const found = await inspectTarGz(made.blob)
    expect(found.blob).toBe(made.blob)
    expect(found.files).toBe(2)
    expect(found.bytes).toBe(8)
  })

  test("something that is not a gzip tar is refused", async () => {
    const { inspectTarGz } = await import("@/lib/pack/targz")
    await expect(inspectTarGz(new Blob(["not an archive"]))).rejects.toMatchObject({
      reason: "invalid",
    })
  })
})
