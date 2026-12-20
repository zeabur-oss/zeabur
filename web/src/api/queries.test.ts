import { afterEach, expect, setSystemTime, spyOn, test } from "bun:test"
import { QueryClient } from "@tanstack/react-query"

import { ApiError, type Problem, type Schemas } from "@/api/client"
import {
  ZEABUR_EVERY,
  jobsInterval,
  projectQuery,
  withoutOwnedJobs,
  zeaburQuery,
} from "@/api/queries"
import { fetching, ownerReference, service } from "@/test/fixtures"

afterEach(() => setSystemTime())

test("an open page learns of an upgrade without a reload", async () => {
  let version = "0.1.1"
  const fetched = spyOn(globalThis, "fetch").mockImplementation(
    fetching(() => Response.json({ version, updateCheck: true })),
  )
  try {
    const client = new QueryClient()
    expect((await client.query(zeaburQuery)).version).toBe("0.1.1")
    version = "0.2.0"
    expect((await client.query(zeaburQuery)).version).toBe("0.1.1")
    setSystemTime(new Date(Date.now() + ZEABUR_EVERY + 1))
    expect((await client.query(zeaburQuery)).version).toBe("0.2.0")
    expect(zeaburQuery.refetchInterval).toBe(ZEABUR_EVERY)
  } finally {
    fetched.mockRestore()
  }
})

test("a Job another object controls is not a service of its own", () => {
  const job = (name: string, ownerReferences: Schemas.Service["ownerReferences"]) =>
    service({ kind: "Job", name, ownerReferences })
  const document = {
    services: [
      job("migrate", []),
      job("nightly-29001", [
        ownerReference({ apiVersion: "batch/v1", kind: "CronJob", name: "nightly" }),
      ]),
      job("adopted", [
        ownerReference({ apiVersion: "v1", kind: "ConfigMap", name: "x", controller: undefined }),
      ]),
    ],
  }
  expect(withoutOwnedJobs(document).services.map((s) => s.name)).toEqual(["migrate", "adopted"])
})

test("the cached project keeps owned Jobs so their service page opens", async () => {
  const document = {
    services: [
      { kind: "Job", name: "migrate", ownerReferences: [] },
      {
        kind: "Job",
        name: "nightly-1",
        ownerReferences: [{ kind: "CronJob", name: "nightly", controller: true }],
      },
    ],
  }
  const fetched = spyOn(globalThis, "fetch").mockImplementation(
    fetching(() => Response.json(document)),
  )
  try {
    const query = projectQuery("p", { poll: false })
    const cached = await new QueryClient().query({ ...query, select: undefined })
    expect(cached.services.map((s) => s.name)).toEqual(["migrate", "nightly-1"])
    expect(query.select?.(cached).services.map((s) => s.name)).toEqual(["migrate"])
  } finally {
    fetched.mockRestore()
  }
})

test("the component Jobs are read again after a failure, but not after a refusal", () => {
  const running = { items: [{ state: "running" }] } as Schemas.ComponentJobList
  expect(jobsInterval(running, new TypeError("Failed to fetch"))).toBe(3_000)
  const answer = (status: number) => new ApiError(status, { status } as Problem)
  expect(jobsInterval(undefined, answer(503))).toBe(30_000)
  expect(jobsInterval(undefined, answer(403))).toBe(false)
})
