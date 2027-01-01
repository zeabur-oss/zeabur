// The files of a bucket in an object store
// (`/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}`).
import {
  bodyOptions,
  countOptions,
  folderOptions,
  type FileBody,
  type Listed,
} from "@/api/file-pages"
import * as zeabur from "@/api/zeabur"
import { queryClient } from "@/api/query-client"
import { nameOf } from "@/api/paths"

/** The bucket the calls go to: its project, its store, and its S3 name. */
export interface BucketPlace {
  project: string
  store: string
  bucket: string
}

const bucketKey = (p: BucketPlace, ...more: string[]) => [
  "project",
  p.project,
  "bucket-files",
  p.store,
  p.bucket,
  ...more,
]

/** Stands for the empty part of a key such as `a//b`, which a path has no room for. */
const EMPTY = "\0"

/** The path of an object's key, or of a folder's prefix, which ends in `/`. */
export const pathOf = (key: string) =>
  key === ""
    ? "/"
    : `/${key
        .replace(/\/$/, "")
        .split("/")
        .map((part) => part || EMPTY)
        .join("/")}`
export const keyOf = (path: string) => path.slice(1).replaceAll(EMPTY, "")
export const prefixOf = (folder: string) => (folder === "/" ? "" : `${keyOf(folder)}/`)

const folderAt = (prefix: string): Listed => {
  const path = pathOf(prefix)
  return { path, name: nameOf(path), folder: true, opens: true }
}

/** One folder, a page of keys at a time. */
export const listingQuery = (p: BucketPlace, folder: string) =>
  folderOptions(bucketKey(p, folder), async (after, signal) => {
    const prefix = prefixOf(folder) || undefined
    const page = await zeabur.listBucketObjects(
      p.project,
      p.store,
      p.bucket,
      { prefix, after },
      { signal },
    )
    const objects = page.objects.map((object): Listed => {
      const path = pathOf(object.key)
      return {
        path,
        name: nameOf(path),
        folder: false,
        size: object.size,
        modified: object.lastModified ?? undefined,
        opens: true,
      }
    })
    return { items: [...page.folders.map(folderAt), ...objects], next: page.next ?? undefined }
  })

/** Where an object downloads from, or shows in the page with `inline`. */
export const objectUrl = (p: BucketPlace, path: string, inline?: boolean) =>
  zeabur.getDownloadBucketObjectUrl(p.project, p.store, p.bucket, {
    key: keyOf(path),
    ...(inline ? { inline } : {}),
  })

export const bucketPreviewQuery = (p: BucketPlace, path: string) =>
  bodyOptions(bucketKey(p, path), async (signal): Promise<FileBody> => {
    const { size, contentType, text, image, tooLarge } = await zeabur.previewBucketObject(
      p.project,
      p.store,
      p.bucket,
      { key: keyOf(path) },
      { signal },
    )
    return {
      path,
      size,
      type: contentType ?? undefined,
      tooLarge,
      text: text ?? undefined,
      image: image ? objectUrl(p, path, true) : undefined,
    }
  })

export const countQuery = (p: BucketPlace, folder: string) =>
  countOptions(bucketKey(p, folder), async (signal) => {
    const { objects, bytes, more } = await zeabur.countBucketObjects(
      p.project,
      p.store,
      p.bucket,
      { prefix: prefixOf(folder) },
      { signal },
    )
    return { files: objects, bytes, more }
  })

/** Marks every read of the bucket as out of date. */
export const refreshBucket = (p: BucketPlace) =>
  queryClient.invalidateQueries({ queryKey: bucketKey(p) })
