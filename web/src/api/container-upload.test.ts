import { afterEach, expect, test } from "bun:test"

import { ApiError, localProblem, type Schemas } from "@/api/client"
import { writeFile } from "@/api/container-upload"

const KIB = 1024
const MIB = 1024 * KIB
const browser = globalThis.WebSocket
afterEach(() => void Object.assign(globalThis, { WebSocket: browser }))

/** An upload of `file`, with the test in the place of the server. */
function upload(file: Blob) {
  const messages: Blob[] = []
  const socket = new EventTarget()
  const send = (message: Blob) => void messages.push(message)
  Object.assign(globalThis, {
    WebSocket: function () {
      return Object.assign(socket, { send })
    },
  })
  const progress: number[] = []
  const over = writeFile("wss://zeabur.test/upload", file, (done) => progress.push(done)).then(
    () => "done",
    (error: unknown) => error as ApiError,
  )
  return {
    over,
    progress,
    messages,
    size: () => messages.reduce((sum, message) => sum + message.size, 0),
    says: (frame: Schemas.UploadFrame) =>
      socket.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(frame) })),
    closes: () => socket.dispatchEvent(new Event("close")),
  }
}

const received = (bytes: number) => ({ type: "received", bytes }) as const
const zeros = (size: number) => new Blob([new Uint8Array(size)])

test("the bytes go in order, in messages the server takes, once it is ready", async () => {
  const bytes = new Uint8Array(200 * KIB + 1).map((_, i) => i / 100)
  const it = upload(new Blob([bytes]))
  expect(it.messages).toEqual([])
  it.says(received(0))
  for (const message of it.messages) expect(message.size).toBeLessThanOrEqual(64 * KIB)
  expect(await new Blob(it.messages).bytes()).toEqual(bytes)
  it.says({ type: "done" })
  expect(await it.over).toBe("done")
})

test("no more than 4 MiB wait for the server", () => {
  const size = 10 * MIB
  const it = upload(zeros(size))
  for (let taken = 0; taken < size; taken += 64 * KIB) {
    it.says(received(taken))
    expect(it.size()).toBe(Math.min(taken + 4 * MIB, size))
  }
})

test("progress is what the container took", () => {
  const it = upload(zeros(MIB))
  it.says(received(0))
  expect(it.size()).toBe(MIB)
  it.says(received(64 * KIB))
  expect(it.progress).toEqual([0, 64 * KIB])
})

test("the file is there only when the server says so", async () => {
  for (const closes of ["at the start", "at the end"]) {
    const it = upload(zeros(KIB))
    it.says(received(0))
    if (closes === "at the end") it.says(received(KIB))
    it.closes()
    const error = (await it.over) as ApiError
    expect(error.status).toBe(0)
    expect(error.message).toBe("The upload was cut off.")
  }
})

test("a refusal is the server's problem, not the close that follows it", async () => {
  const problem = localProblem(409, "It exists.")
  const it = upload(zeros(KIB))
  it.says({ type: "error", problem })
  it.closes()
  const error = (await it.over) as ApiError
  expect(error.status).toBe(409)
  expect(error.problem).toEqual(problem)
  expect(it.messages).toEqual([])
})
