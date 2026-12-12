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
