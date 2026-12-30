// Protocol: crates/zeabur-api/src/pods/files/upload.rs.
import { ApiError, type Schemas } from "@/api/client"
import { cutOff } from "@/api/upload"

/** The largest message the server takes. */
const MESSAGE = 64 * 1024
/** The most bytes on their way. A line that carries more than this in one round trip waits. */
const WINDOW = 4 * 1024 * 1024

/** Writes a file in a container over `url`, the WebSocket of `uploadFile`. Progress is what the
 * container took, not what the browser and the proxies between hold. */
export function writeFile(url: string, file: Blob, onProgress?: (done: number) => void) {
  return new Promise<void>((resolve, reject) => {
    const socket = new WebSocket(url)
    let sent = 0
    socket.addEventListener("message", ({ data }: MessageEvent<string>) => {
      const frame = JSON.parse(data) as Schemas.UploadFrame
      switch (frame.type) {
        case "done":
          return resolve()
        case "error":
          return reject(new ApiError(frame.problem.status, frame.problem))
        case "received":
          onProgress?.(frame.bytes)
          while (sent < file.size && sent + MESSAGE <= frame.bytes + WINDOW) {
            const message = file.slice(sent, sent + MESSAGE)
            socket.send(message)
            sent += message.size
          }
      }
    })
    // Nothing to do after `done` or `error`.
    socket.addEventListener("close", () => reject(cutOff()))
  })
}
