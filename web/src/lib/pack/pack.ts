// Packs a folder as the gzip tar Zeabur Builder builds (docs/archive-source.md in its repository):
// what `.gitignore` and `.dockerignore` leave in, without `.git`. A browser does not tell a file's
// mode, so a file that starts with `#!` is made executable; a zip's own modes and links are kept.
import { dirname, excluder, ignoreKindOf, type IgnoreFile } from "@/lib/pack/ignore"
import { MAX_PACKED, MAX_UNPACKED } from "@/lib/pack/limits"
import { named, UnreadableError, type SourceFile } from "@/lib/pack/source"
import { tarParts } from "@/lib/pack/tar"

export interface Packed {
  blob: Blob
  /** Files in the archive. */
  files: number
  /** Files an ignore file or `.git` left out. */
  left: number
  /** The files together, unpacked. */
  bytes: number
  /** The paths in the archive, when the files were packed here. */
  paths?: readonly string[]
}

/** The folder is past a limit; the largest top-level entries, to leave out. */
export class TooLarge extends Error {
  readonly limit: "packed" | "unpacked"
  readonly largest: { name: string; bytes: number }[]

  constructor(limit: "packed" | "unpacked", largest: { name: string; bytes: number }[]) {
    super(limit)
    this.limit = limit
    this.largest = largest
  }
}

/** A link points out of the folder, or a file is below a link. */
class LinkError extends Error {
  readonly reason = "link"
}

/** Whether a link at `entry` with `target` stays inside the folder, as Zeabur Builder checks. */
export function linkStaysInside(entry: string, target: string): boolean {
  let depth = entry.split("/").length - 1
  let named = false
  if (target === "" || target.startsWith("/")) return false
  for (const part of target.split("/")) {
    if (part === "" || part === ".") continue
    if (part !== "..") named = true
    else if (named || depth-- <= 0) return false
  }
  return true
}

function checkLinks(files: readonly SourceFile[]) {
  const links = new Set(files.filter((f) => f.link !== undefined).map((f) => f.path))
  if (links.size === 0) return
  for (const { path, link } of files) {
    if (link !== undefined && !linkStaysInside(path, link)) throw new LinkError(path)
    for (let folder = dirname(path); folder !== ""; folder = dirname(folder))
      if (links.has(folder)) throw new LinkError(path)
  }
}

async function startsWithShebang(file: Blob): Promise<boolean> {
  return file.size >= 2 && (await file.slice(0, 2).text()) === "#!"
}

function largestEntries(files: readonly SourceFile[]) {
  const sizes = new Map<string, number>()
  for (const file of files) {
    const top = file.path.split("/")[0] ?? file.path
    sizes.set(top, (sizes.get(top) ?? 0) + file.data.size)
  }
  const total = [...sizes.values()].reduce((sum, bytes) => sum + bytes, 0)
  return [...sizes]
    .map(([name, bytes]) => ({ name, bytes }))
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, 3)
    .filter((entry, i) => i === 0 || entry.bytes >= total / 10)
}

async function gzip(parts: BlobPart[]): Promise<Blob> {
  const stream = new Blob(parts).stream().pipeThrough(new CompressionStream("gzip"))
  return new Response(stream).blob()
}

/** The text of an ignore file; `undefined` for a link, or when it can't be read as UTF-8. */
async function ignoreText(file: SourceFile): Promise<string | undefined> {
  if (file.link !== undefined) return undefined
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(await file.data.arrayBuffer())
  } catch {
    return undefined
  }
}

/** The files that the ignore files leave in. An ignore file that can't be read stops it when a file
 * in its folder, or below, would stay. */
async function keptFiles(files: readonly SourceFile[]) {
  const read: IgnoreFile[] = []
  const unread: string[] = []
  for (const file of files) {
    const kind = ignoreKindOf(file.path)
    if (!kind) continue
    const text = await ignoreText(file)
    if (text === undefined) unread.push(file.path)
    else read.push({ folder: dirname(file.path), kind, text })
  }
  const leavesOut = excluder(read)
  const kept = files.filter((file) => !leavesOut(file.path))
  const missing = unread.find((path) => {
    const folder = path.slice(0, path.lastIndexOf("/") + 1)
    return kept.some((file) => file.path.startsWith(folder))
  })
  if (missing !== undefined) throw new UnreadableError(missing, "ignoreFile")
  return kept
}

export async function pack(files: readonly SourceFile[]): Promise<Packed> {
  const kept = await keptFiles(files)
  checkLinks(kept)
  const bytes = kept.reduce((total, file) => total + file.data.size, 0)
  if (bytes > MAX_UNPACKED) throw new TooLarge("unpacked", largestEntries(kept))
  const tarFiles = []
  for (const file of kept)
    tarFiles.push({
      path: file.path,
      data: file.data,
      executable: file.executable ?? (await named(file.path, startsWithShebang(file.data))),
      link: file.link,
    })
  const blob = await gzip(tarParts(tarFiles))
  if (blob.size > MAX_PACKED) throw new TooLarge("packed", largestEntries(kept))
  return {
    blob,
    files: kept.length,
    left: files.length - kept.length,
    bytes,
    paths: kept.map((file) => file.path),
  }
}
