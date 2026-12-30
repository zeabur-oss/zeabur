import { expect, test } from "bun:test"

import { ApiError, localProblem } from "@/api/client"
import { retrying, sendParts } from "@/api/upload"

// The cases are those of Uppy's `S3Uploader` (packages/@uppy/aws-s3), written anew.

const MIB = 1024 * 1024
const refused = (status: number) => new ApiError(status, localProblem(status, "refused"))
const wait = () => Promise.resolve()

/** Sends `size` bytes; `answers` are the failures of the next requests. */
async function sent(size: number, answers: (ApiError | undefined)[] = [], fixed?: number) {
  const parts: { start: number; size: number }[] = []
  const progress: number[] = []
  const over = sendParts(new Blob([new Uint8Array(size)]), {
    size: fixed,
    wait,
    onProgress: (done) => progress.push(done),
    send: (part, start, onProgress) => {
      onProgress(part.size / 2)
      const failure = answers.shift()
      if (failure) return Promise.reject(failure)
      parts.push({ start, size: part.size })
      return Promise.resolve()
    },
  })
  const error = await over.then(
    () => undefined,
    (e: unknown) => e,
  )
  return { parts, progress, error }
}

test("the parts follow each other and make the whole file", async () => {
  const { parts, progress } = await sent(200 * MIB + 1)
  let end = 0
  for (const part of parts) {
    expect(part.start).toBe(end)
    expect(part.size).toBeLessThanOrEqual(64 * MIB)
    end += part.size
  }
  expect(end).toBe(200 * MIB + 1)
  for (const part of parts.slice(0, -1)) expect(part.size).toBeGreaterThanOrEqual(5 * MIB)
  expect(progress.at(-1)).toBe(end)
})

test("a part that fails is sent again alone, in the smallest size", async () => {
  for (const status of [0, 408, 429, 500, 502, 503, 504]) {
    const { parts, progress, error } = await sent(30 * MIB, [undefined, refused(status)])
    expect(error).toBeUndefined()
    expect(parts.slice(0, 2)).toEqual([
      { start: 0, size: 5 * MIB },
      { start: 5 * MIB, size: 5 * MIB },
    ])
    // Back to what the server has, not to zero.
    expect(progress.slice(2, 4)).toEqual([10 * MIB, 5 * MIB])
  }
})

test("a refusal ends the upload at once", async () => {
  for (const status of [400, 401, 403, 404, 409, 413]) {
    const { parts, error } = await sent(30 * MIB, [undefined, refused(status)])
    expect((error as ApiError).status).toBe(status)
    expect(parts).toEqual([{ start: 0, size: 5 * MIB }])
  }
})

test("a part that keeps failing ends the upload", async () => {
  const always = Array.from({ length: 100 }, () => refused(503))
  const { parts, error } = await sent(MIB, always)
  expect((error as ApiError).status).toBe(503)
  expect(parts).toEqual([])
})

test("parts of one size keep it, also after a failure", async () => {
  const { parts } = await sent(7, [undefined, refused(0)], 3)
  expect(parts).toEqual([
    { start: 0, size: 3 },
    { start: 3, size: 3 },
    { start: 6, size: 1 },
  ])
})

test("each wait is longer than the one before, and a bug is not tried again", async () => {
  const waits: number[] = []
  const longer = (ms: number) => {
    waits.push(ms)
    return Promise.resolve()
  }
  await retrying(() => Promise.reject(refused(503)), undefined, longer).catch(() => undefined)
  expect(waits).toEqual(waits.toSorted((a, b) => a - b))
  expect(new Set(waits).size).toBe(waits.length)

  let asked = 0
  const broken = () => {
    asked += 1
    return Promise.reject(new Error("a bug"))
  }
  await retrying(broken, undefined, longer).catch(() => undefined)
  expect(asked).toBe(1)
})
