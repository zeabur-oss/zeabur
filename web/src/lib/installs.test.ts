import { beforeEach, describe, expect, mock, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { buildsQuery, queryClient, templatesQuery } from "@/api/queries"
import { componentPlan, projectBuilds } from "@/test/fixtures"

const applied: Schemas.ComponentRequest[] = []
let answer: () => Promise<{ plan: Schemas.ComponentPlan }>

void mock.module("@/api/zeabur", () => ({
  applyComponent: (_id: string, request: Schemas.ComponentRequest) => {
    applied.push(request)
    return answer()
  },
}))

const { dismissInstall, installOf, installs, startInstall } = await import("@/lib/installs")

const plan = (done: boolean, state: Schemas.ComponentStep["state"] = "ready") =>
  componentPlan({
    done,
    steps: [{ component: "velero", release: "velero", state, writes: [] }],
  })

const settled = () =>
  new Promise<void>((resolve) => {
    const stop = () => {
      if (!installs.get().some((i) => i.running)) resolve()
      else setTimeout(stop, 1)
    }
    stop()
  })

const job = {
  id: "velero",
  name: "Velero",
  action: "install" as const,
  values: { velero: { secrets: { "velero/velero-credentials/cloud": "x" } } },
  takeOver: [
    { kind: "HelmChart", name: "velero", namespace: "kube-system", fields: [".spec.version"] },
  ],
}

describe("installs", () => {
  beforeEach(() => {
    applied.length = 0
    installs.set([])
  })

  test("an install runs with no dialog and keeps its last plan when it is done", async () => {
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall(job, "v1")
    await settled()
    expect(applied).toEqual([
      {
        action: "install",
        catalogVersion: "v1",
        values: { velero: { secrets: { "velero/velero-credentials/cloud": "x" } } },
        takeOver: job.takeOver,
      },
    ])
    expect(installOf(installs.get(), "velero")).toMatchObject({ running: false, plan: plan(true) })
  })

  test("an install whose Job runs is written once and left to the Job", async () => {
    answer = () => Promise.resolve({ plan: { ...plan(false, "pending"), job: "running" } })
    startInstall(job, "v1")
    await settled()
    expect(applied).toHaveLength(1)
    expect(installOf(installs.get(), "velero")).toBeUndefined()
  })

  test("a take-over runs the Job again with force-conflicts", async () => {
    answer = () => Promise.resolve({ plan: { ...plan(false, "pending"), job: "running" } })
    startInstall({ ...job, values: {}, takeOver: [], forceConflicts: true }, "v1")
    await settled()
    expect(applied[0]).toMatchObject({ action: "install", forceConflicts: true })
  })

  test("a finished install makes every query read again, so what needed the component clears", async () => {
    const history = ["project", "shop", "history", "web", "7d"]
    queryClient.setQueryData(templatesQuery.queryKey, { items: [] })
    queryClient.setQueryData(buildsQuery("shop").queryKey, projectBuilds())
    queryClient.setQueryData(history, { available: false })
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall(job, "v1")
    await settled()
    for (const key of [templatesQuery.queryKey, buildsQuery("shop").queryKey, history])
      expect(queryClient.getQueryState(key)?.isInvalidated).toBe(true)
  })

  test("a failed step stops the install, and the person can dismiss it", async () => {
    answer = () => Promise.resolve({ plan: plan(false, "failed") })
    startInstall(job, "v1")
    await settled()
    expect(applied).toHaveLength(1)
    dismissInstall("velero")
    expect(installs.get()).toEqual([])
  })

  test("a refused apply stops the install with the problem", async () => {
    answer = () => Promise.reject(new Error("forbidden"))
    startInstall(job, "v1")
    await settled()
    expect(installOf(installs.get(), "velero")?.error?.message).toBe("forbidden")
  })

  test("a running install is not dismissed or started twice", () => {
    answer = () => new Promise(() => undefined)
    startInstall(job, "v1")
    startInstall(job, "v1")
    dismissInstall("velero")
    expect(applied).toHaveLength(1)
    expect(installOf(installs.get(), "velero")?.running).toBe(true)
  })
})
