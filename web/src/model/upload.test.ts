import { describe, expect, spyOn, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { retryUpload, startUpload, waitForPlace } from "@/model/upload"
import { buildRun, echoT, projectBuilds } from "@/test/fixtures"

describe("waiting for the run", () => {
  const quick = { interval: 1, sleep: async () => undefined }

  test("it ends when the run takes its folder", async () => {
    const answers = [undefined, buildRun(), buildRun({ takesUpload: true })]
    let read = 0
    const found = await waitForPlace(async () => answers[read++], quick)
    expect(found?.takesUpload).toBe(true)
    expect(read).toBe(3)
  })

  test("it ends when the run has failed", async () => {
    const failed = buildRun({ phase: "Failed", message: "not allowed" })
    expect(await waitForPlace(async () => failed, quick)).toBe(failed)
  })

  test("it gives up in time", async () => {
    expect(await waitForPlace(async () => buildRun(), { ...quick, timeout: 5 })).toBeUndefined()
  })
})

/** The run of each folder sent, answered when the test says so. */
function sending() {
  const sent: { run: string; answer: (status?: number) => void }[] = []
  class Sent {
    upload = {}
    status = 200
    responseText = ""
    run = ""
    onload?: () => void
    open(_method: string, url: string) {
      this.run = /build-runs\/([^/]+)\//.exec(url)?.[1] ?? ""
    }
    setRequestHeader() {}
    send() {
      const answer = (status = 200) => {
        this.status = status
        this.responseText = JSON.stringify({ upload: this.run })
        this.onload?.()
      }
      sent.push({ run: this.run, answer })
    }
  }
  Object.assign(globalThis, { XMLHttpRequest: Sent })
  return sent
}

/** A server that creates `site-1`, `site-2`… for each plan. `ended` is each folder that arrived
 * whole. */
function server({ onPlan }: { onPlan?: () => void } = {}) {
  const applied: Schemas.Change[] = []
  const ended: string[] = []
  let plans = 0
  const names = ["first", "second", "site-1", "site-2"]
  const answer = (url: string, init?: RequestInit) => {
    const [, run, last] = /build-runs\/([^/]+)\/(source\/uploads|source)/.exec(url) ?? []
    if (last === "source/uploads") return { upload: "s", chunkSize: 1_000 }
    if (run) {
      ended.push(run)
      return { digest: "sha256:1" }
    }
    if (init?.method !== "POST")
      return projectBuilds({
        runs: { items: names.map((name) => buildRun({ name, takesUpload: true })) },
      })
    const body = JSON.parse(String(init.body)) as Schemas.ApplyRequest
    if (body.writes) {
      applied.push(...body.changes)
      return { applied: [] }
    }
    plans += 1
    onPlan?.()
    const target = { apiVersion: "builder.zeabur.com/v1alpha1", kind: "BuildRun" }
    return {
      objects: [{ target: { ...target, name: `site-${plans}` }, write: { type: "create" } }],
    }
  }
  const browser = globalThis.XMLHttpRequest
  const fetched = spyOn(globalThis, "fetch").mockImplementation(
    Object.assign(
      async (input: string | URL | Request, init?: RequestInit) =>
        Response.json(answer(input instanceof Request ? input.url : String(input), init)),
      { preconnect: fetch.preconnect },
    ),
  )
  const sent = sending()
  return {
    applied,
    ended,
    sent,
    [Symbol.dispose]() {
      fetched.mockRestore()
      globalThis.XMLHttpRequest = browser
    },
  }
}

const upload = (run?: string) =>
  startUpload({ project: "shop", build: "site", blob: new Blob(["folder"]), run, t: echoT })

const until = async (ready: () => unknown) => {
  while (!ready()) await Bun.sleep(1)
}

test("the folder goes to the run of the plan, with no plan of its own", async () => {
  using api = server()
  const done = upload("first")
  await until(() => api.sent[0])
  api.sent[0]?.answer()
  await done
  expect(api.ended).toEqual(["first"])
  expect(api.applied).toEqual([])
})

test("a later upload to the same Build stops an earlier one", async () => {
  using api = server()
  const first = upload("first")
  await until(() => api.sent.length === 1)
  const second = upload("second")
  await until(() => api.sent.length === 2)
  api.sent[1]?.answer()
  await second
  api.sent[0]?.answer()
  await first
  expect(api.sent.map((s) => s.run)).toEqual(["first", "second"])
})

test("a later upload stops the plan of an earlier one before it is applied", async () => {
  let second: Promise<void> | undefined
  using api = server({ onPlan: () => (second = upload("second")) })
  const first = upload()
  await until(() => api.sent[0])
  api.sent[0]?.answer()
  await Promise.all([first, second])
  expect(api.applied).toEqual([])
  expect(api.ended).toEqual(["second"])
})

test("trying again makes a new run for the folder still in memory", async () => {
  using api = server()
  const change: Schemas.Change = { op: "upload", build: "site" }
  const first = upload()
  await until(() => api.sent[0])
  api.sent[0]?.answer(409)
  await first
  expect(api.ended).toEqual([])
  retryUpload("shop", "site", echoT)
  await until(() => api.sent[1])
  expect(api.sent.map((s) => s.run)).toEqual(["site-1", "site-2"])
  expect(api.applied).toEqual([change, change])
})
