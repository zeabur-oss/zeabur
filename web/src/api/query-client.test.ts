import { afterEach, expect, setSystemTime, spyOn, test } from "bun:test"
import { QueryClient, QueryObserver } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { ZEABUR_EVERY, zeaburQuery } from "@/api/queries/cluster"
import { buildsQuery } from "@/api/queries/deployments"
import { eventsAboutQuery } from "@/api/queries/events"
import { imageInspectionQuery } from "@/api/queries/create"
import { projectQuery, withoutOwnedJobs } from "@/api/queries/projects"
import { queryClient, refreshFollowers, soon } from "@/api/query-client"
import { starting } from "@/api/queries/databases"
import { volumeRestoresQuery } from "@/api/queries/backups"
import {
  buildRun,
  database,
  fetching,
  ownerReference,
  pod,
  projectBuilds,
  service,
} from "@/test/fixtures"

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
    const query = projectQuery("p")
    const cached = await new QueryClient().query({ ...query, select: undefined })
    expect(cached.services.map((s) => s.name)).toEqual(["migrate", "nightly-1"])
    expect(query.select?.(cached).services.map((s) => s.name)).toEqual(["migrate"])
  } finally {
    fetched.mockRestore()
  }
})

test("a database is on its way until its members are up and its backups have ended", () => {
  const { backups } = database()
  const run = (outcome: Schemas.BackupOutcome) => ({
    backups: { ...backups, runs: [{ name: "now", outcome, provider: "cnpg", targets: [] }] },
  })
  const on = (over: Partial<Schemas.Database>) => starting([database(over)])
  expect(on({ pods: [pod()] })).toBe(false)
  expect(on({ pods: [pod(), pod({ ready: false, health: "warn", phase: "Pending" })] })).toBe(true)
  expect(on({ pods: [pod({ ready: false, health: "fail", phase: "Failed" })] })).toBe(false)
  expect(on({ restored: { from: "original", stage: "restoring" } })).toBe(true)
  expect(on({ restored: { from: "original", stage: "unknown" } })).toBe(false)
  expect(on(run("running"))).toBe(true)
  expect(on(run("succeeded"))).toBe(false)
})

test("events are asked for by the objects they are about, in addresses a proxy accepts", async () => {
  const name = "a-deployment-whose-name-is-as-long-as-kubernetes-lets-it-be-here"
  const objects = [
    `Deployment/${name}`,
    ...Array.from({ length: 150 }, (_, n) => `Pod/${name.slice(0, 46)}-7d9c5b8f6d-${n}`),
  ]
  const asked: URL[] = []
  const fetched = spyOn(globalThis, "fetch").mockImplementation(
    Object.assign(
      async (input: string | URL | Request) => {
        asked.push(new URL(String(input), "http://zeabur.test"))
        return Response.json({ items: [], totalSize: 0 })
      },
      { preconnect: fetch.preconnect },
    ),
  )
  try {
    await new QueryClient().query(eventsAboutQuery("shop", objects))
    expect(asked.every(({ pathname, search }) => pathname.length + search.length < 8192)).toBe(true)
    expect(asked.flatMap((url) => url.searchParams.get("regarding")?.split(","))).toEqual(objects)
  } finally {
    fetched.mockRestore()
  }
})

test("an image is asked for by its name and a number, and forgotten once no form shows it", () => {
  const body = {
    image: "ghcr.io/a/b",
    registry: { server: "ghcr.io", username: "ada", password: "hunter2" },
  }
  const query = imageInspectionQuery("shop", body, 7)
  expect(JSON.stringify(query.queryKey)).toBe('["project","shop","image","ghcr.io/a/b",7]')
  expect(query.gcTime).toBe(0)
})

test("what moves is read every 5 seconds, and every 30 once it has moved for 10 minutes", () => {
  const start = Date.now()
  const query = { state: { error: null } }
  setSystemTime(start)
  expect(soon(query, true)).toBe(5_000)
  setSystemTime(start + 9 * 60_000)
  expect(soon(query, true)).toBe(5_000)
  setSystemTime(start + 10 * 60_000)
  expect(soon(query, true)).toBe(30_000)
  expect(soon(query, false)).toBe(false)
  expect(soon(query, true)).toBe(5_000)
})

test("the restores of a disk are read again while one runs or a read failed", async () => {
  const every = async (
    outcome: Schemas.BackupOutcome,
    error?: Partial<Schemas.Status>,
    logError?: Partial<Schemas.Status>,
  ) => {
    const client = new QueryClient()
    const answer = { error, errors: [], restores: [{ outcome, logError }] }
    const fetched = spyOn(globalThis, "fetch").mockImplementation(
      fetching(() => Response.json(answer)),
    )
    const asked = new QueryObserver(client, volumeRestoresQuery("shop", "data"))
    try {
      await asked.refetch()
      const { refetchInterval } = asked.options
      return typeof refetchInterval === "function"
        ? refetchInterval(asked.getCurrentQuery())
        : refetchInterval
    } finally {
      fetched.mockRestore()
    }
  }
  expect(await every("running")).toBe(5_000)
  expect(await every("succeeded")).toBe(false)
  expect(await every("succeeded", { code: 503 })).toBe(5_000)
  expect(await every("succeeded", { code: 404 })).toBe(false)
  expect(await every("unknown", undefined, { code: 503 })).toBe(5_000)
  expect(await every("unknown", undefined, { code: 404 })).toBe(false)
})

test("the backups that a disk can be restored from are read again when the project changed", async () => {
  const { queryKey } = volumeRestoresQuery("shop", "data")
  queryClient.setQueryData(queryKey, { errors: [], restores: [], snapshots: [] })
  await refreshFollowers("shop", false)
  expect(queryClient.getQueryState(queryKey)?.isInvalidated).toBe(true)
  queryClient.clear()
})
