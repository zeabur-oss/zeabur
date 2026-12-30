// Sends a packed folder to the Build it is for.
import type { Schemas } from "@/api/client"
import { putPart, retrying, sendParts } from "@/api/upload"
import * as zeabur from "@/api/zeabur"

async function sha256(blob: Blob): Promise<string> {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer()))
  return `sha256:${Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("")}`
}

/** Sends `blob` in chunks for the token `request`, while `current` says so. */
export async function sendSource(
  project: string,
  build: string,
  request: string,
  blob: Blob,
  onProgress: (sent: number) => void,
  current: () => boolean = () => true,
): Promise<Schemas.UploadedSource> {
  const digest = await sha256(blob)
  let { upload, chunkSize: size } = await zeabur.startBuildSource(project, build, { request })
  await sendParts(blob, {
    size,
    onProgress,
    send: async (chunk, start, onChunk) => {
      if (!current()) throw new Error("A newer upload took over.")
      const url = zeabur.getUploadBuildSourceChunkUrl(project, build, { request, upload, start })
      upload = (await putPart<Schemas.SourceUpload>(url, chunk, onChunk)).upload
    },
  })
  const completion = { request, upload, digest, size: blob.size }
  return retrying(() => zeabur.completeBuildSource(project, build, completion))
}
