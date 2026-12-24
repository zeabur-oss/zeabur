import { afterEach, expect, setSystemTime, spyOn, test } from "bun:test"
import { QueryClient } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import {
  ZEABUR_EVERY,
  buildsQuery,
  projectQuery,
  SETTLED_POLL,
  withoutOwnedJobs,
  zeaburQuery,
} from "@/api/queries"
import { buildRun, projectBuilds, fetching, ownerReference, service } from "@/test/fixtures"

afterEach(() => setSystemTime())

test("a failed refresh leaves stale history until the next authorized list", async () => {
  const client = new QueryClient()
  const query = { ...buildsQuery("shop"), retry: false, staleTime: 0 }
  const full = projectBuilds({ error: undefined, runs: { items: [buildRun()] } })
  let response = Response.json(full)
  const fetched = spyOn(globalThis, "fetch").mockImplementation(fetching(() => response))
  try {
    await client.query(query)
    response = new Response(null, { status: 503 })
    await expect(client.query(query)).rejects.toThrow()
    expect(client.getQueryState(query.queryKey)?.status).toBe("error")
    expect(client.getQueryData(query.queryKey)?.runs).toEqual(full.runs)
    response = Response.json(full)
    expect((await client.query(query)).runs).toEqual(full.runs)
    const refused = { error: { code: 403, reason: "Forbidden", message: "buildruns forbidden" } }
    response = Response.json(projectBuilds({ error: undefined, runs: refused }))
    await client.query(query)
    expect(client.getQueryData(query.queryKey)?.runs).toEqual(refused)
    response = Response.json(projectBuilds({ error: undefined, runs: { items: [] } }))
    expect((await client.query(query)).errors).toEqual([])
  } finally {
    fetched.mockRestore()
  }
})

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

test("a project is read more often while a service rolls out", () => {
  const client = new QueryClient()
  const query = projectQuery("p")
  const every = query.refetchInterval
  if (typeof every !== "function") throw new Error("refetchInterval is not a function")
  const after = (health: Schemas.Health) => {
    client.setQueryData(["project", "p"], {
      services: [service({ status: { health, word: "rollingOut" } })],
    })
    return every(client.getQueryCache().build(client, { ...query, queryKey: [...query.queryKey] }))
  }
  expect(after("ok")).toBe(SETTLED_POLL)
  expect(after("progress")).toBeLessThan(SETTLED_POLL)
})
