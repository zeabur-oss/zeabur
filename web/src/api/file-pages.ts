// What a file manager reads, whether the files are a container's or a bucket's.
import { infiniteQueryOptions, queryOptions } from "@tanstack/react-query"

/** One entry of a folder. */
export interface Listed {
  /** From `/`, without a `/` at its end. */
  path: string
  name: string
  folder: boolean
  /** Absent for a folder, and where it is not known. */
  size?: number
  /** As RFC 3339. */
  modified?: string
  /** It is a symbolic link. */
  link?: boolean
  /** It leads somewhere: a file to read or a folder to list, not a socket or a broken link. */
  opens: boolean
}

export interface FolderPage {
  items: Listed[]
  /** Reads the next page. */
  next?: string
  /** How many entries the folder has when `items` stops short of them and has no next page. */
  total?: number
}

export interface FileBody {
  /** The file read, links resolved. */
  path: string
  size: number
  /** Its `Content-Type`, where the file has one, which a save keeps. */
  type?: string
  text?: string
  /** Where to show it from when it is an image. */
  image?: string
  /** It is larger than what is shown. */
  tooLarge: boolean
}

export interface FolderCount {
  files: number
  bytes: number
  /** There are more than `files`. */
  more: boolean
}

type Key = readonly unknown[]

export const folderOptions = (
  key: Key,
  read: (after: string | undefined, signal: AbortSignal) => Promise<FolderPage>,
) =>
  infiniteQueryOptions({
    queryKey: [...key, "list"],
    queryFn: ({ pageParam, signal }) => read(pageParam, signal),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next,
    staleTime: 5_000,
  })

export const foundOptions = (
  key: Key,
  read: (signal: AbortSignal) => Promise<{ items: Listed[]; more: boolean }>,
) =>
  queryOptions({
    queryKey: [...key, "found"],
    queryFn: ({ signal }) => read(signal),
    staleTime: 5_000,
  })

export const bodyOptions = (key: Key, read: (signal: AbortSignal) => Promise<FileBody>) =>
  queryOptions({
    queryKey: [...key, "body"],
    queryFn: ({ signal }) => read(signal),
    staleTime: 0,
  })

export const countOptions = (key: Key, read: (signal: AbortSignal) => Promise<FolderCount>) =>
  queryOptions({
    queryKey: [...key, "count"],
    queryFn: ({ signal }) => read(signal),
    staleTime: 0,
  })

/** For a folder that is searched among the entries already read. */
export const nothingFound = foundOptions(["files", "unsearched"], () =>
  Promise.resolve({ items: [], more: false }),
)

export type FolderOptions = ReturnType<typeof folderOptions>
export type FoundOptions = ReturnType<typeof foundOptions>
export type BodyOptions = ReturnType<typeof bodyOptions>
export type CountOptions = ReturnType<typeof countOptions>
