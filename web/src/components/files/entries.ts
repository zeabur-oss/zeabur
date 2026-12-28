import type { Listed } from "@/api/file-pages"
import { join, within } from "@/api/paths"
import { diffLines } from "@/lib/diff"

/** One row of a list. A bucket can hold an object and a folder at one path. */
export const idOf = ({ path, folder }: Pick<Listed, "path" | "folder">) =>
  folder ? `${path}/` : path

export type Column = "name" | "modified" | "size"
export interface Order {
  by: Column
  down: boolean
}

const names = new Intl.Collator("en", { numeric: true })

/** Folders first, then by the column, then by name. */
export function sorted(entries: readonly Listed[], { by, down }: Order): Listed[] {
  const measure = (e: Listed) => (by === "size" ? (e.size ?? 0) : Date.parse(e.modified ?? "") || 0)
  const sign = down ? -1 : 1
  return entries.toSorted(
    (a, b) =>
      Number(b.folder) - Number(a.folder) ||
      sign * (by === "name" ? names.compare(a.name, b.name) : measure(a) - measure(b)) ||
      names.compare(a.name, b.name),
  )
}

/** The part of a file's name before its extension; the whole of a folder's or a dot file's. */
export function stemOf(name: string, folder: boolean): string {
  const dot = name.lastIndexOf(".")
  return folder || dot <= 0 ? name : name.slice(0, dot)
}

/** `name`, or `name-2`, `name-3` and on, with its extension kept: the first that is not taken. */
export async function freeName(
  name: string,
  folder: boolean,
  taken: (name: string) => Promise<boolean>,
): Promise<string> {
  const stem = stemOf(name, folder)
  let free = name
  for (let count = 2; await taken(free); count++)
    free = `${stem}-${count}${name.slice(stem.length)}`
  return free
}

/** What to do with a name that is taken. */
export type Answer = "skip" | "both" | "replace"

/** What a folder has at a name. */
export type Names = (name: string) => Promise<"file" | "folder" | undefined>

/** Where each thing goes in a folder once its taken names are answered for; `replace` when it takes
 * the place of a file that is there. A name given to one thing is never given to another. */
export async function* placed<T>(
  things: readonly T[],
  folder: string,
  names: Names,
  answer: Answer,
  of: (thing: T) => { name: string; folder: boolean; own: boolean },
): AsyncGenerator<{ thing: T; to: string; replace: boolean }> {
  const given = new Set<string>()
  const taken = async (name: string) => given.has(name) || (await names(name)) !== undefined
  for (const thing of things) {
    const { name, folder: isFolder, own } = of(thing)
    const there = own ? undefined : await names(name)
    if (there && answer === "skip") continue
    const replace = there === "file" && answer === "replace" && !given.has(name)
    const free = replace ? name : await freeName(name, isFolder, taken)
    given.add(free)
    yield { thing, to: join(folder, free), replace }
  }
}

/** What a name is wrong for; one path segment is right. */
export function badName(name: string): "slash" | "reserved" | undefined {
  if (name.includes("/")) return "slash"
  return name === "." || name === ".." || name.includes("\0") ? "reserved" : undefined
}

/** Without what is inside another of them, which goes where its folder goes. */
export const topmost = (entries: readonly Listed[]) =>
  entries.filter(
    (e) => !entries.some((f) => f.folder && f.path !== e.path && within(e.path, f.path)),
  )

/** The entries that can go to `folder`: not into themselves, nor, for a move, to where they are. */
export const goingTo = (
  entries: readonly Listed[],
  folder: string,
  { moving }: { moving: boolean },
) =>
  topmost(entries).filter(
    (e) => !(e.folder && within(folder, e.path)) && !(moving && e.path === join(folder, e.name)),
  )

/** The editor ends every line with `\n`. */
export const toLineFeeds = (text: string) => text.replaceAll("\r\n", "\n")

/** `text`, typed over `original` in the editor, with the line ends of the file: an unchanged line
 * keeps its own, a changed one that of the line it replaces, and a new one ends as the line before. */
export function withLineEndsOf(original: string, text: string) {
  const ends: string[] = original.match(/\r?\n/g) ?? []
  if (!ends.includes("\r\n")) return text
  if (!ends.includes("\n")) return text.replaceAll("\n", "\r\n")
  let line = 0
  let end = ends[0]
  let written: string | undefined
  let removed: string[] = []
  let added: string[] = []
  // The end goes before the next line, so none follows the last one.
  const write = (typed: string, own: string | undefined) => {
    written = written === undefined ? typed : `${written}${end}${typed}`
    end = own ?? end
  }
  const replace = () => {
    added.forEach((typed, i) => write(typed, removed[i]))
    removed = []
    added = []
  }
  for (const { kind, text: typed } of diffLines(toLineFeeds(original), text)) {
    if (kind === "add") {
      added.push(typed)
      continue
    }
    const own = ends[line++]
    if (kind === "remove") {
      if (own) removed.push(own)
    } else {
      replace()
      write(typed, own)
    }
  }
  replace()
  return written ?? ""
}
