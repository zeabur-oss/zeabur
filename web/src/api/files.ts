// The files of a container (`/api/v1/projects/{project}/pods/{pod}/files`).
import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import {
  bodyOptions,
  folderOptions,
  foundOptions,
  type FileBody,
  type Listed,
} from "@/api/file-pages"
import { imageType, readImage } from "@/api/images"
import * as zeabur from "@/api/zeabur"
import { queryClient } from "@/api/query-client"
import { join, nameOf } from "@/api/paths"

/** Where the calls go: the pod, its container, and the debug container that reads for it. */
export interface ContainerPlace {
  project: string
  pod: string
  container: string
  via?: string
}

/** The container and its reader, as every call names them. */
export const reader = ({ container, via }: ContainerPlace) =>
  via ? { container, via } : { container }

const filesKey = (project: string, pod: string) => ["project", project, "files", pod]
const placeKey = (p: ContainerPlace, ...more: string[]) => [
  ...filesKey(p.project, p.pod),
  p.container,
  p.via,
  ...more,
]

export const filesQuery = (project: string, pod: string, container: string) =>
  queryOptions({
    queryKey: [...filesKey(project, pod), container],
    queryFn: async ({ signal }) => await zeabur.getFiles(project, pod, { container }, { signal }),
    staleTime: 0,
  })

const listed = (
  folder: string,
  { name, type, size, modified, link }: Schemas.FileEntry,
): Listed => ({
  path: join(folder, name),
  name,
  folder: type === "directory",
  link,
  size: type === "file" ? (size ?? undefined) : undefined,
  modified: new Date(modified * 1000).toISOString(),
  opens: type === "file" || type === "directory",
})

/** What the kernel shows as files, which the top folder leaves out. */
const kernel = new Set(["proc", "sys", "dev"])

export const listQuery = (p: ContainerPlace, path: string) =>
  folderOptions(placeKey(p, path), async (_, signal) => {
    const list = await zeabur.listFiles(p.project, p.pod, { ...reader(p), path }, { signal })
    const items = path === "/" ? list.items.filter((e) => !kernel.has(e.name)) : list.items
    return {
      items: items.map((e) => listed(path, e)),
      total: list.more || list.items.length < list.totalSize ? list.totalSize : undefined,
    }
  })

export const findQuery = (p: ContainerPlace, path: string, filter: string) =>
  foundOptions(placeKey(p, path, filter), async (signal) => {
    const found = await zeabur.searchFiles(
      p.project,
      p.pod,
      { ...reader(p), path, filter },
      { signal },
    )
    return { items: found.items.map((m) => listed(m.folder, m.entry)), more: found.more }
  })

/** What the container has at a path, if anything. */
export async function entryAt(p: ContainerPlace, folder: string, name: string) {
  const list = await zeabur.listFiles(p.project, p.pod, {
    ...reader(p),
    path: folder,
    filter: name,
  })
  const found = list.items.find((e) => e.name === name)
  return found && listed(folder, found)
}

export const contentUrl = (p: ContainerPlace, path: string) =>
  zeabur.getDownloadFileUrl(p.project, p.pod, { ...reader(p), path })

export const archiveUrl = (p: ContainerPlace, path: string) =>
  zeabur.getDownloadFolderUrl(p.project, p.pod, { ...reader(p), path })

export const previewQuery = (p: ContainerPlace, path: string) =>
  bodyOptions(placeKey(p, path), async (signal): Promise<FileBody> => {
    const { text, ...file } = await zeabur.previewFile(
      p.project,
      p.pod,
      { ...reader(p), path },
      { signal },
    )
    const body = { ...file, text: text ?? undefined }
    const type = body.text === undefined ? imageType(nameOf(path), file.size) : undefined
    return type ? { ...body, image: await readImage(contentUrl(p, path), type, signal) } : body
  })

/** Marks every read of a pod's files as out of date. */
export const refreshFiles = (project: string, pod: string) =>
  queryClient.invalidateQueries({ queryKey: filesKey(project, pod) })
