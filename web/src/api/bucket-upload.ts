import type { BucketPlace } from "@/api/bucket-files"
import type { Schemas } from "@/api/client"
import { PART, putBytes, putPart, retrying, sendParts } from "@/api/upload"
import * as zeabur from "@/api/zeabur"

/** Writes an object: a small one in one request, a larger one in parts. */
export async function writeObject(
  { project, store, bucket }: BucketPlace,
  key: string,
  file: Blob,
  { replace, onProgress }: { replace: boolean; onProgress?: (done: number) => void },
) {
  if (file.size <= PART) {
    const query = { key, ...(replace ? { replace } : {}) }
    await putBytes(zeabur.getUploadBucketObjectUrl(project, store, bucket, query), file, onProgress)
    return
  }
  const contentType = file.type || undefined
  const start = { key, replace, contentType }
  const { upload } = await zeabur.startBucketUpload(project, store, bucket, start)
  // The gateway keeps the parts of an upload that nobody ends, also when the page is closed.
  const abort = () =>
    void zeabur
      .abortBucketUpload(project, store, bucket, { key, upload }, { keepalive: true })
      .catch(() => undefined)
  globalThis.addEventListener("pagehide", abort)
  try {
    const etags: string[] = []
    await sendParts(file, {
      onProgress,
      send: async (bytes, _start, onPart) => {
        const part = etags.length + 1
        const url = zeabur.getUploadBucketPartUrl(project, store, bucket, { key, upload, part })
        etags.push((await putPart<Schemas.BucketPart>(url, bytes, onPart)).etag)
      },
    })
    const completion = { key, upload, etags, replace }
    await retrying(() => zeabur.completeBucketUpload(project, store, bucket, completion))
  } catch (error) {
    abort()
    throw error
  } finally {
    globalThis.removeEventListener("pagehide", abort)
  }
}
