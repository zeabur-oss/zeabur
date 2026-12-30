// Sends a packed folder to the BuildRun that waits for it.
import type { Schemas } from "@/api/client"
import { putPart, retrying, sendParts } from "@/api/upload"
import * as zeabur from "@/api/zeabur"

async function sha256(blob: Blob): Promise<string> {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer()))
  return `sha256:${Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("")}`
}

/** Sends `blob` in chunks while `current` says so. */
export async function sendSource(
  project: string,
  run: string,
  blob: Blob,
  onProgress: (sent: number) => void,
  current: () => boolean = () => true,
): Promise<Schemas.UploadedSource> {
  const stillCurrent = () => {
    if (!current()) throw new Error("A newer upload took over.")
  }
  const digest = await sha256(blob)
  let { upload, chunkSize: size } = await zeabur.startBuildSource(project, run)
  await sendParts(blob, {
    size,
    onProgress,
    send: async (chunk, start, onChunk) => {
      stillCurrent()
      const url = zeabur.getUploadBuildSourceChunkUrl(project, run, { upload, start })
      upload = (await putPart<Schemas.SourceUpload>(url, chunk, onChunk)).upload
    },
  })
  const completion = { upload, digest, size: blob.size }
  return retrying(async () => {
    // The end of the upload starts the build.
    stillCurrent()
    return zeabur.completeBuildSource(project, run, completion)
  })
}
