// Sends a packed folder to the Build it is for. XMLHttpRequest, not fetch, for the upload's
// progress.
import { ApiError, localProblem, type Problem, type Schemas } from "@/api/client"
import { getUploadBuildSourceUrl } from "@/api/zeabur"
import { REQUEST_HEADERS } from "@/auth/session"

/** The folder as raw bytes; the browser sets `Content-Length`. */
export function sendSource(
  project: string,
  build: string,
  request: string,
  blob: Blob,
  onProgress: (sent: number) => void,
) {
  return new Promise<Schemas.UploadedSource>((resolve, reject) => {
    const http = new XMLHttpRequest()
    http.open("POST", getUploadBuildSourceUrl(project, build, { request }))
    http.setRequestHeader("content-type", "application/gzip")
    for (const [name, value] of Object.entries(REQUEST_HEADERS)) http.setRequestHeader(name, value)
    http.upload.onprogress = (event) => onProgress(event.loaded)
    http.onload = () => {
      let answer: unknown
      try {
        answer = JSON.parse(http.responseText)
      } catch {
        // A proxy's own page, also with a 200.
        const problem = localProblem(http.status, `The server answered ${http.status}.`)
        return reject(new ApiError(http.status, problem))
      }
      if (http.status >= 200 && http.status < 300) return resolve(answer as Schemas.UploadedSource)
      reject(new ApiError(http.status, answer as Problem))
    }
    http.onerror = () => reject(new ApiError(0, localProblem(0, "The upload was cut off.")))
    http.send(blob)
  })
}
