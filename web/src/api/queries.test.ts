import { afterEach, expect, setSystemTime, spyOn, test } from "bun:test"
import { QueryClient } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { ZEABUR_EVERY, withoutOwnedJobs, zeaburQuery } from "@/api/queries"

afterEach(() => setSystemTime())

test("an open page learns of an upgrade without a reload", async () => {
  let version = "0.1.1"
  const fetched = spyOn(globalThis, "fetch").mockImplementation((async () =>
    Response.json({ version, updateCheck: true })) as unknown as typeof fetch)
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
  const service = (name: string, ownerReferences: Record<string, unknown>[]) =>
    ({ kind: "Job", name, ownerReferences }) as unknown as Schemas.Service
  const document = {
    services: [
      service("migrate", []),
      service("nightly-29001", [{ kind: "CronJob", name: "nightly", controller: true }]),
      service("adopted", [{ kind: "ConfigMap", name: "x" }]),
    ],
  } as unknown as Schemas.ProjectDocument
  expect(withoutOwnedJobs(document).services.map((s) => s.name)).toEqual(["migrate", "adopted"])
})
