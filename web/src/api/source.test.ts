import { afterEach, expect, test } from "bun:test"

import { ApiError } from "@/api/client"
import { sendSource } from "@/api/source"
import { answering, restore } from "@/test/uploads"

afterEach(restore)

const chunks = "/api/v1/projects/shop/build-runs/site-1/source/uploads/chunk"
const start = { upload: "s-0", chunkSize: 3 }
const pushed = { digest: "sha256:1" }
const send = (current?: () => boolean) =>
  sendSource("shop", "site-1", new Blob(["sevenby"]), () => undefined, current)

test("each chunk goes where the answer before it says, then the digest ends the upload", async () => {
  const asked = answering([
    { json: start },
    { json: { upload: "s-1" } },
    { json: { upload: "s-2" } },
    { json: { upload: "s-3" } },
    { json: pushed },
  ])
  expect((await send()).digest).toBe(pushed.digest)
  expect(
    asked
      .filter(({ url }) => url.pathname === chunks)
      .map(({ url, body }) => [
        url.searchParams.get("upload"),
        url.searchParams.get("start"),
        body,
      ]),
  ).toEqual([
    ["s-0", "0", "sev"],
    ["s-1", "3", "enb"],
    ["s-2", "6", "y"],
  ])
  expect(JSON.parse(asked.at(-1)?.body ?? "")).toEqual({
    upload: "s-3",
    // printf sevenby | sha256sum
    digest: "sha256:49faf589993e6f554d782cfdf74551a2d63f2de7b0e90d0d94533c61cfc51755",
    size: 7,
  })
})

test("an answer that is not JSON ends the upload with its status", async () => {
  answering([{ json: start }, { text: "<html>A proxy's own page</html>" }])
  const error = await send().catch((e: unknown) => e)
  expect(error).toBeInstanceOf(ApiError)
  expect((error as ApiError).problem.detail).toBe("The server answered 200.")
})

test("a problem in JSON is the one shown", async () => {
  answering([{ json: start }, { status: 409, json: { status: 409, detail: "Upload it again." } }])
  const error = await send().catch((e: unknown) => e)
  expect((error as ApiError).problem.detail).toBe("Upload it again.")
})

test("a newer upload stops the older one at its next chunk", async () => {
  const asked = answering([{ json: start }, { json: { upload: "s-1" } }])
  let left = 1
  await send(() => left-- > 0).catch(() => undefined)
  expect(asked.filter(({ url }) => url.pathname === chunks)).toHaveLength(1)
})

test("an upload that a newer one took over does not start its build", async () => {
  const asked = answering([
    { json: start },
    { json: { upload: "s-1" } },
    { json: { upload: "s-2" } },
    { json: { upload: "s-3" } },
    { json: pushed },
  ])
  let left = 3
  await send(() => left-- > 0).catch(() => undefined)
  expect(asked).toHaveLength(4)
})
