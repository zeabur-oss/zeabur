// Sends files. XMLHttpRequest, not fetch, for the progress.
import { ApiError, localProblem, type Problem } from "@/api/client"
import { REQUEST_HEADERS } from "@/auth/session"

const MIB = 1024 * 1024
/** The smallest part S3 takes, but for the last one. */
export const PART = 5 * MIB
/** Cloudflare refuses a request of more than 100 MB. */
const LARGEST_PART = 64 * MIB
const MAX_PARTS = 10_000
/** A part that took less makes the next one twice as large. */
const QUICK_MS = 5_000
const WAITS_MS = [1_000, 2_000, 4_000, 8_000, 16_000]

const notOurs = (status: number) =>
  new ApiError(status, localProblem(status, `The server answered ${status}.`))

export const cutOff = () => new ApiError(0, localProblem(0, "The upload was cut off."))

/** PUTs `body` as raw bytes and resolves to the answer's text; the browser sets
 * `Content-Length`. */
export function putBytes(url: string, body: Blob, onProgress?: (done: number) => void) {
  return new Promise<string>((resolve, reject) => {
    const request = new XMLHttpRequest()
    request.open("PUT", url)
    for (const [name, value] of Object.entries(REQUEST_HEADERS))
      request.setRequestHeader(name, value)
    request.upload.onprogress = (event) => onProgress?.(event.loaded)
    request.onload = () => {
      if (request.status >= 200 && request.status < 300) return resolve(request.responseText)
      try {
        reject(new ApiError(request.status, JSON.parse(request.responseText) as Problem))
      } catch {
        reject(notOurs(request.status))
      }
    }
    request.onerror = () => reject(cutOff())
    request.send(body)
  })
}

/** [`putBytes`] for an answer in JSON. */
export async function putPart<T>(url: string, part: Blob, onProgress: (done: number) => void) {
  const answer = await putBytes(url, part, onProgress)
  try {
    return JSON.parse(answer) as T
  } catch {
    // A proxy's own page.
    throw notOurs(200)
  }
}

const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))

function passes(error: unknown): boolean {
  // `fetch` rejects with a TypeError when the connection is lost.
  if (!(error instanceof ApiError)) return error instanceof TypeError
  const { status } = error
  return status === 0 || status === 408 || status === 429 || status >= 500
}

/** Runs `request` again when the connection or the server failed, after a longer wait each time. */
export async function retrying<T>(
  request: () => Promise<T>,
  onRetry?: () => void,
  wait: (ms: number) => Promise<void> = sleep,
): Promise<T> {
  for (const ms of WAITS_MS) {
    try {
      return await request()
    } catch (error) {
      if (!passes(error)) throw error
      onRetry?.()
      await wait(ms)
    }
  }
  return request()
}

interface Parts {
  /** Sends the part that begins at byte `start`. */
  send: (part: Blob, start: number, onProgress: (done: number) => void) => Promise<void>
  onProgress?: (done: number) => void
  /** The one size of every part but the last. Left out: it follows the speed of the line, so that
   * a part takes seconds on a slow one and a fast one needs few requests. */
  size?: number
  wait?: (ms: number) => Promise<void>
}

/** Sends `blob` in parts, one after the other. A part that fails is sent again alone. */
export async function sendParts(blob: Blob, { send, onProgress, size, wait }: Parts) {
  const least = size ?? Math.max(PART, Math.ceil(blob.size / MAX_PARTS))
  const most = size ?? Math.max(LARGEST_PART, least)
  let next = least
  for (let start = 0; start < blob.size;) {
    let part = blob.slice(start, start + next)
    let began = 0
    await retrying(
      () => {
        began = performance.now()
        part = blob.slice(start, start + next)
        return send(part, start, (done) => onProgress?.(start + Math.min(done, part.size)))
      },
      () => {
        next = least
        onProgress?.(start)
      },
      wait,
    )
    if (performance.now() - began < QUICK_MS) next = Math.min(next * 2, most)
    start += part.size
    onProgress?.(start)
  }
}
