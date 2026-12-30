import { describe, expect, spyOn, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Build } from "@/model/builds"
import { newRequest, startUpload, waitForToken } from "@/model/upload"
import { build as projectBuild, echoT, projectBuilds } from "@/test/fixtures"

const build = (uploadRequest?: string) => ({ name: "site", uploadRequest }) as Build

describe("upload", () => {
  test("each request is new and short enough for the Build to answer", () => {
    const a = newRequest(1_800_000_000_000)
    const b = newRequest(1_800_000_000_000, () => 0.5)
    expect(a).not.toBe(b)
    for (const request of [a, b]) expect(request).toMatch(/^[a-z0-9]{1,63}$/)
  })

  test("it waits for the Build to answer this request, not an older one", async () => {
    const answers = [build(), build("old"), build("u1")]
    let read = 0
    const found = await waitForToken(async () => answers[read++], "u1", {
      interval: 1,
      sleep: async () => undefined,
    })
    expect(found).toBe(true)
    expect(read).toBe(3)
  })

  test("it gives up when the Build never answers", async () => {
    const found = await waitForToken(async () => build("old"), "u1", {
      timeout: 5,
      interval: 1,
      sleep: async () => undefined,
    })
    expect(found).toBe(false)
  })
})

/** The folder of each request sent, answered when the test says so. */
function sending() {
  const sent: { request: string | null; answer: (digest: string) => void }[] = []
  class Sent {
    upload = {}
    status = 200
    responseText = ""
    request: string | null = null
    onload?: () => void
    open(_method: string, url: string) {
      this.request = new URL(url, "http://zeabur.test").searchParams.get("request")
    }
    setRequestHeader() {}
    send() {
      sent.push({
        request: this.request,
        answer: (digest) => {
          this.responseText = JSON.stringify({ upload: digest })
          this.onload?.()
        },
      })
    }
  }
  Object.assign(globalThis, { XMLHttpRequest: Sent })
  return sent
}

/** Answers what is no request for a folder's upload with `answer`. */
const answersFetch = (answer: (init?: RequestInit) => Promise<Response>) =>
  spyOn(globalThis, "fetch").mockImplementation(
    Object.assign(
      async (input: string | URL | Request, init?: RequestInit) =>
        sourceAnswer(input, init) ?? answer(init),
      { preconnect: fetch.preconnect },
    ),
  )

/** Answers the start and the end of a folder's upload. The digest is what its chunk answered. */
function sourceAnswer(input: string | URL | Request, init?: RequestInit) {
  const url = input instanceof Request ? input.url : String(input)
  if (url.includes("/source/uploads")) return Response.json({ upload: "s", chunkSize: 1_000 })
  if (!url.endsWith("/source")) return undefined
  const { upload } = JSON.parse(String(init?.body)) as Schemas.SourceCompletion
  return Response.json({ digest: upload })
}

test("an upload that ends after a later one to the same Build does not replace it", async () => {
  const browser = globalThis.XMLHttpRequest
  let answered = "first"
  const planned: Schemas.Change[] = []
  const fetched = answersFetch(async (init?: RequestInit) => {
    if (init?.method !== "POST")
      return Response.json(
        projectBuilds({ builds: [projectBuild({ name: "site", uploadRequest: answered })] }),
      )
    const body = JSON.parse(String(init.body)) as Schemas.ApplyRequest
    if (!body.writes) planned.push(...body.changes)
    return Response.json(body.writes ? { applied: [] } : { objects: [] })
  })
  const sent = sending()
  const upload = (request: string) =>
    startUpload({ project: "shop", build: "site", blob: new Blob([request]), request, t: echoT })
  try {
    const first = upload("first")
    while (sent.length < 1) await Bun.sleep(1)
    answered = "second"
    const second = upload("second")
    while (sent.length < 2) await Bun.sleep(1)
    sent[1]?.answer("sha256:second")
    await second
    sent[0]?.answer("sha256:first")
    await first
    expect(sent.map((s) => s.request)).toEqual(["first", "second"])
    expect(planned).toEqual([
      { op: "archiveDigest", build: "site", request: "second", digest: "sha256:second" },
    ])
  } finally {
    fetched.mockRestore()
    globalThis.XMLHttpRequest = browser
  }
})

for (const op of ["uploadToken", "archiveDigest"]) {
  test(`a later upload stops a pending ${op} plan before apply`, async () => {
    const browser = globalThis.XMLHttpRequest
    const sent = sending()
    const upload = (request?: string) =>
      startUpload({ project: "shop", build: "site", blob: new Blob(["folder"]), request, t: echoT })
    const applied: Schemas.Change[] = []
    let uploadRequest = "first"
    let second: Promise<void> | undefined
    const fetched = answersFetch(async (init?: RequestInit) => {
      if (init?.method !== "POST") {
        return Response.json(
          projectBuilds({ builds: [projectBuild({ name: "site", uploadRequest })] }),
        )
      }
      const body = JSON.parse(String(init.body)) as Schemas.ApplyRequest
      const change = body.changes[0]
      if (body.writes) {
        applied.push(...body.changes)
        if (change?.op === "uploadToken") throw new Error("stale token request")
        return Response.json({ applied: [] })
      }
      if (change?.op === op && !second) {
        uploadRequest = "second"
        second = upload("second")
      }
      return Response.json({ objects: [] })
    })
    try {
      const first = upload(op === "uploadToken" ? undefined : "first")
      if (op === "archiveDigest") {
        while (!sent[0]) await Bun.sleep(1)
        sent[0].answer("sha256:first")
      }
      while (!sent.some((s) => s.request === "second")) await Bun.sleep(1)
      sent.find((s) => s.request === "second")?.answer("sha256:second")
      await second
      await first
      expect(applied).toEqual([
        { op: "archiveDigest", build: "site", request: "second", digest: "sha256:second" },
      ])
    } finally {
      fetched.mockRestore()
      globalThis.XMLHttpRequest = browser
    }
  })
}
