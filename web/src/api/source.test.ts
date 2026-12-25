import { afterEach, expect, test } from "bun:test"

import { ApiError } from "@/api/client"
import { sendSource } from "@/api/source"

const browser = globalThis.XMLHttpRequest
afterEach(() => {
  globalThis.XMLHttpRequest = browser
})

/** Every request is answered with `status` and `responseText`. */
function answering(status: number, responseText: string) {
  class Answered {
    upload = {}
    status = status
    responseText = responseText
    onload?: () => void
    open() {}
    setRequestHeader() {}
    send() {
      this.onload?.()
    }
  }
  Object.assign(globalThis, { XMLHttpRequest: Answered })
}

const send = () => sendSource("shop", "site", "u1", new Blob(["x"]), () => undefined)

test("an answer that is not JSON ends the upload with its status", async () => {
  for (const status of [200, 502]) {
    answering(status, "<html>A proxy's own page</html>")
    const error = await send().catch((e: unknown) => e)
    expect(error).toBeInstanceOf(ApiError)
    expect((error as ApiError).problem.detail).toBe(`The server answered ${status}.`)
  }
})

test("an answer in JSON is the digest or the problem", async () => {
  answering(200, JSON.stringify({ digest: "sha256:1" }))
  expect((await send()).digest).toBe("sha256:1")
  answering(413, JSON.stringify({ status: 413, detail: "Too large." }))
  const error = await send().catch((e: unknown) => e)
  expect((error as ApiError).problem.detail).toBe("Too large.")
})
