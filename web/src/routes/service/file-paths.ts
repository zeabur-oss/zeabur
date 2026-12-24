import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import type { Place } from "@/api/files"

export type Files = Schemas.Files
export type Mount = Schemas.FileMount
export type Entry = Schemas.FileEntry

/** The container and reader of a place, as the files endpoints take them. */
export const reader = (p: Place) => ({
  ...(p.container ? { container: p.container } : {}),
  ...(p.via ? { via: p.via } : {}),
})

export const contentUrl = (p: Place, path: string) =>
  zeabur.getDownloadFileUrl(p.project, p.pod, { ...reader(p), path })

export const join = (folder: string, name: string) =>
  folder === "/" ? `/${name}` : `${folder}/${name}`
export const parentOf = (path: string) => path.slice(0, path.lastIndexOf("/")) || "/"
export const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1)
export const within = (path: string, folder: string) =>
  folder === "/" || path === folder || path.startsWith(`${folder}/`)

/** The mount a path is in: the deepest that holds it. */
export function mountOf(mounts: Mount[], path: string): Mount | undefined {
  return mounts
    .filter((m) => within(path, m.path))
    .reduce<Mount | undefined>((a, m) => (!a || m.path.length > a.path.length ? m : a), undefined)
}

/** Whether a file of the mount can be saved in place. A save replaces the file, and a file that is
 * itself a mount cannot be replaced. */
export const savable = (mount: Mount | undefined) => mount?.readOnly === false && !mount.file

/** `/` and each folder on the way to `path`. */
export function foldersOf(path: string): { path: string; name: string }[] {
  let at = "/"
  return path
    .split("/")
    .filter(Boolean)
    .map((name) => {
      at = join(at, name)
      return { path: at, name }
    })
}

/** Where the files open: a database at its disk, anything else where its program starts. */
export function startFolder(files: Files, database: boolean): string {
  const disk = files.mounts.find((m) => m.kind === "claim" && !m.file)
  if (database && disk) return disk.path
  // The debug container does not reach the image, so `/` shows what it does reach.
  return files.reader.kind === "container" ? (files.workingDir ?? "/") : "/"
}

/** Whether the reader cannot reach a path: a debug container has its own files where the image's
 * are, so it reads only what is mounted. */
export const outOfReach = (files: Files, path: string) =>
  files.reader.kind === "debugContainer" && mountOf(files.mounts, path)?.kind === "image"

/** The ConfigMap or Secret behind a mount, for its editor. */
export interface Source {
  kind: "ConfigMap" | "Secret"
  name: string
}

export function sourceOf(mount: Mount | undefined): Source | undefined {
  if (!mount?.object) return undefined
  if (mount.kind === "configMap") return { kind: "ConfigMap", name: mount.object }
  if (mount.kind === "secret") return { kind: "Secret", name: mount.object }
  return undefined
}

/** The key of the ConfigMap or Secret behind `mount` that a file is made of, when known. */
export function keyOf(mount: Mount, path: string): string | undefined {
  const inMount = path.slice(mount.path.length + 1)
  const inVolume = [mount.subPath, inMount].filter(Boolean).join("/")
  return mount.items ? new Map(Object.entries(mount.items)).get(inVolume) : inVolume
}

/** A text area ends every line with `\n`; a file written with `\r\n` keeps its own ends. */
export const toLineFeeds = (text: string) => text.replaceAll("\r\n", "\n")
export const withLineEndsOf = (original: string, text: string) =>
  original.includes("\r\n") ? text.replaceAll("\n", "\r\n") : text
