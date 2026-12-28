import { beforeEach, describe, expect, mock, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { componentPlan, projectBuilds } from "@/test/fixtures"

const applied: Schemas.ComponentStepRequest[] = []
const read: Schemas.ComponentRequest[] = []
let answer: () => Promise<{ plan: Schemas.ComponentPlan }>
let now: () => Promise<Schemas.ComponentPlan>

void mock.module("@/api/zeabur", () => ({
  applyComponent: (_id: string, request: Schemas.ComponentStepRequest) => {
    applied.push(request)
    return answer()
  },
  planComponent: (_id: string, request: Schemas.ComponentRequest) => {
    read.push(request)
    return now()
  },
}))

const { buildsQuery, queryClient, templatesQuery } = await import("@/api/queries")
const { dismissInstall, installOf, installs, startInstall } = await import("@/lib/installs")

const plan = (done: boolean, state: Schemas.ComponentStep["state"] = "ready") =>
  componentPlan({
    done,
    steps: [{ id: "velero/velero", component: "velero", release: "velero", state, writes: [] }],
  })

const chart = { op: "apply", kind: "HelmChart", name: "velero", namespace: "kube-system" } as const

/** What the person reviewed: one step, which writes a chart. */
const reviewed = componentPlan({
  next: "velero/velero",
  steps: [
    {
      id: "velero/velero",
      component: "velero",
      release: "velero",
      state: "pending",
      writes: [{ ...chart, yaml: "kind: HelmChart", takeOver: false }],
    },
  ],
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
  values: { velero: { secrets: { "velero/velero-backup-key/key": "x" } } },
  takeOver: [
    { kind: "HelmChart", name: "velero", namespace: "kube-system", fields: [".spec.version"] },
  ],
}

describe("installs", () => {
  beforeEach(() => {
    applied.length = 0
    read.length = 0
    now = () => Promise.resolve(plan(false, "failed"))
    installs.set([])
  })

  test("a completed install keeps its last plan and forgets the submitted Secret", async () => {
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall(job, reviewed)
    await settled()
    expect(applied).toEqual([
      {
        action: "install",
        settingsVersions: {},
        catalogVersion: "v1",
        step: { id: "velero/velero", writes: [chart] },
        values: { velero: { secrets: { "velero/velero-backup-key/key": "x" } } },
        takeOver: job.takeOver,
      },
    ])
    expect(installOf(installs.get(), "velero")).toMatchObject({ running: false, plan: plan(true) })
    expect(installOf(installs.get(), "velero")?.values.velero?.secrets).toBeUndefined()
  })

  test("removal sends the uid from the review", async () => {
    const removal = { ...chart, op: "delete" as const, uid: "original" }
    const planToRemove = componentPlan({
      ...reviewed,
      steps: reviewed.steps.map((step) => ({ ...step, writes: [{ ...removal, takeOver: false }] })),
    })
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall({ ...job, action: "remove" }, planToRemove)
    await settled()
    expect(applied[0]?.step.writes).toEqual([removal])
  })

  test("a finished install makes every query read again, so what needed the component clears", async () => {
    const history = ["project", "shop", "history", "web", "7d"]
    queryClient.setQueryData(templatesQuery.queryKey, { items: [] })
    queryClient.setQueryData(buildsQuery("shop").queryKey, projectBuilds())
    queryClient.setQueryData(history, { available: false })
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall(job, reviewed)
    await settled()
    for (const key of [templatesQuery.queryKey, buildsQuery("shop").queryKey, history])
      expect(queryClient.getQueryState(key)?.isInvalidated).toBe(true)
  })

  test("a failed step keeps the Secret for another try until dismissal", async () => {
    answer = () => Promise.resolve({ plan: plan(false, "failed") })
    startInstall(job, reviewed)
    await settled()
    expect(applied).toHaveLength(1)
    expect(installOf(installs.get(), "velero")?.values).toEqual(job.values)
    dismissInstall("velero")
    expect(installs.get()).toEqual([])
  })

  test("a refused apply stops the install with the problem and the plan as it is now", async () => {
    answer = () => Promise.reject(new Error("forbidden"))
    now = () => Promise.resolve(plan(false, "waiting"))
    startInstall(job, reviewed)
    await settled()
    const install = installOf(installs.get(), "velero")
    expect(install?.error?.message).toBe("forbidden")
    expect(install?.values).toEqual(job.values)
    expect(install?.plan).toEqual(plan(false, "waiting"))
  })

  test("a plan with no step due is only read", async () => {
    now = () => Promise.resolve(plan(true))
    startInstall(job, plan(false, "waiting"))
    await settled()
    expect(applied).toEqual([])
    expect(read).toEqual([
      { action: "install", values: job.values, takeOver: job.takeOver, settingsVersions: {} },
    ])
    expect(installOf(installs.get(), "velero")?.plan?.done).toBe(true)
  })

  test("a lost apply response forgets the Secret when the next read confirms completion", async () => {
    answer = () => Promise.reject(new Error("lost response"))
    now = () => Promise.resolve(plan(true))
    startInstall(job, reviewed)
    await settled()
    expect(installOf(installs.get(), "velero")?.values.velero?.secrets).toBeUndefined()
  })

  test("a running install is not dismissed or started twice", () => {
    answer = () => new Promise(() => undefined)
    startInstall(job, reviewed)
    startInstall(job, reviewed)
    dismissInstall("velero")
    expect(applied).toHaveLength(1)
    expect(installOf(installs.get(), "velero")?.running).toBe(true)
  })
})
