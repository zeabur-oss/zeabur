import {
  bucketPreviewQuery,
  countQuery,
  keyOf,
  listingQuery,
  objectUrl,
  prefixOf,
  refreshBucket,
  type BucketPlace,
} from "@/api/bucket-files"
import { ApiError } from "@/api/client"
import { queryClient } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { PlainDocument } from "@/components/files/document"
import type { FileAction, FileSource } from "@/components/files/source"
import { putBytes } from "@/components/files/uploads"
import { nameOf, parentOf } from "@/api/paths"

const object: ReadonlySet<FileAction> = new Set(["move", "copy", "delete", "preview", "edit"])
/** S3 has no folders to move: only the objects whose keys begin with the folder's name. */
const folder: ReadonlySet<FileAction> = new Set(["add", "delete"])
const reading: ReadonlySet<FileAction> = new Set(["preview"])

/** The files of a bucket, read and changed through the store's S3 gateway. */
export function bucketSource(place: BucketPlace, why: string | undefined): FileSource {
  const { project, store, bucket } = place
  return {
    why,
    Document: PlainDocument,
    list: (at) => listingQuery(place, at),
    read: (path) => bucketPreviewQuery(place, path),
    count: (at) => countQuery(place, at),
    locate: async (path) => {
      const [first] = (await queryClient.infiniteQuery(listingQuery(place, path))).pages
      if (path === "/" || (first && first.items.length > 0)) return { folder: path }
      try {
        await queryClient.query(bucketPreviewQuery(place, path))
      } catch (error) {
        if (error instanceof ApiError && error.status === 404) return undefined
        throw error
      }
      return { folder: parentOf(path), file: nameOf(path) }
    },
    allows: (entry) => (why ? reading : entry.folder ? folder : object),
    mark: () => undefined,
    note: () => undefined,
    download: (entry) => (entry.folder ? undefined : objectUrl(place, entry.path)),
    address: keyOf,
    write: (path, file, { replace, onProgress }) =>
      putBytes(
        zeabur.getUploadBucketObjectUrl(project, store, bucket, {
          key: keyOf(path),
          ...(replace ? { replace } : {}),
        }),
        file,
        onProgress,
      ),
    makeFolder: (path) =>
      zeabur.makeBucketFolder(project, store, bucket, { prefix: prefixOf(path) }),
    move: (from, to, replace) =>
      zeabur.moveBucketObject(project, store, bucket, {
        from: keyOf(from),
        to: keyOf(to),
        replace,
      }),
    copy: (from, to, replace) =>
      zeabur.copyBucketObject(project, store, bucket, {
        from: keyOf(from),
        to: keyOf(to),
        replace,
      }),
    remove: (entry) =>
      zeabur.deleteBucketObjects(
        project,
        store,
        bucket,
        entry.folder ? { prefix: prefixOf(entry.path) } : { key: keyOf(entry.path) },
      ),
    refresh: () => refreshBucket(place),
  }
}
