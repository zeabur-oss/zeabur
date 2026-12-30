import { afterEach, expect, test } from "bun:test"

import { writeObject } from "@/api/bucket-upload"
import { ApiError } from "@/api/client"
import { PART } from "@/api/upload"
import { answering, restore } from "@/test/uploads"

afterEach(restore)

const base = "/api/v1/projects/lab/object-storage/files/buckets/uploads"
const write = (size: number, replace = false) =>
  writeObject(
    { project: "lab", store: "files", bucket: "uploads" },
    "docs/film.mp4",
    new File(["a".repeat(size)], "film.mp4", { type: "video/mp4" }),
    { replace },
  ).then(
    () => undefined,
    (e: unknown) => e,
  )
const asks = (asked: ReturnType<typeof answering>) =>
  asked.map(({ method, url }) => `${method} ${url.pathname.slice(base.length)}`)

/** Uppy's "sends an empty file with a single PUT". */
test("a file that fits in one part is one request", async () => {
  for (const size of [0, PART]) {
    const asked = answering([{ status: 204 }])
    expect(await write(size)).toBeUndefined()
    expect(asks(asked)).toEqual(["PUT /object"])
  }
})

test("a larger file goes in parts, and the tags end it", async () => {
  const asked = answering([
    { json: { upload: "id-1" } },
    { json: { etag: '"a"' } },
    { json: { etag: '"b"' } },
    { status: 204 },
  ])
  expect(await write(PART + 1, true)).toBeUndefined()
  expect(asks(asked)).toEqual([
    "POST /uploads",
    "PUT /uploads/part",
    "PUT /uploads/part",
    "POST /uploads/completion",
  ])
  expect(JSON.parse(asked[0]?.body ?? "")).toEqual({
    key: "docs/film.mp4",
    replace: true,
    contentType: "video/mp4",
  })
  expect(asked.slice(1, 3).map(({ url }) => Object.fromEntries(url.searchParams))).toEqual([
    { key: "docs/film.mp4", upload: "id-1", part: "1" },
    { key: "docs/film.mp4", upload: "id-1", part: "2" },
  ])
  expect(JSON.parse(asked[3]?.body ?? "")).toEqual({
    key: "docs/film.mp4",
    upload: "id-1",
    etags: ['"a"', '"b"'],
    replace: true,
  })
})

/** s3transfer's `test_upload_failure_invokes_abort` (tests/functional/test_upload.py). */
test("an upload that fails is aborted", async () => {
  const refused = { status: 403, json: { status: 403, detail: "Not allowed." } }
  for (const answers of [
    [refused, { status: 204 }],
    [{ json: { etag: "a" } }, { json: { etag: "b" } }, refused, { status: 204 }],
  ]) {
    const asked = answering([{ json: { upload: "id-1" } }, ...answers])
    const error = await write(PART + 1)
    expect((error as ApiError).status).toBe(403)
    const last = asked.at(-1)
    expect(`${last?.method} ${last?.url.pathname}`).toBe(`DELETE ${base}/uploads`)
    expect(last?.url.searchParams.get("upload")).toBe("id-1")
  }
})

test("a page that closes aborts its upload", async () => {
  const asked = answering([{ json: { upload: "id-1" } }, { lost: true }, { status: 204 }])
  void write(PART + 1)
  while (asked.length < 2) await Bun.sleep(1)
  globalThis.dispatchEvent(new Event("pagehide"))
  while (asked.length < 3) await Bun.sleep(1)
  expect(asks(asked).at(-1)).toBe("DELETE /uploads")
})
