import { setImmediate } from "node:timers/promises"
import { afterEach, beforeEach, describe, expect, jest, mock, test } from "bun:test"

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

const { queryClient } = await import("@/api/query-client")
const { templatesQuery } = await import("@/api/queries/create")
const { buildsQuery } = await import("@/api/queries/deployments")
const { dismissInstall, installOf, installs, isRunning, startInstall } =
  await import("@/model/installs")

const plan = (done: boolean, state: Schemas.ComponentStep["state"] = "ready") =>
  componentPlan({
    done,
    progress: {
      component: "velero",
      action: "install",
      verdict: done ? "done" : state === "waiting" ? "waiting" : "failed",
      next: state === "waiting" ? "wait" : undefined,
      continues: state === "waiting",
    },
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
      if (!installs.get().some(isRunning)) resolve()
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
    expect(installOf(installs.get(), "velero")).toMatchObject({
      finishedAt: expect.any(Number),
      plan: plan(true),
    })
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

  test("a failed refresh preserves the completed step and resumes only after review", async () => {
    const next = { ...reviewed.steps[0], id: "velero/location", release: "location" }
    const remaining = componentPlan({
      next: next.id,
      steps: [...plan(true).steps, next],
      progress: {
        component: "velero",
        action: "install",
        verdict: "needsReview",
        step: next.id,
        completed: ["velero/velero"],
        next: "review",
      },
    })
    const waiting = componentPlan({
      ...remaining,
      next: undefined,
      steps: [...plan(true).steps, { ...next, state: "waiting" }],
      progress: { ...remaining.progress, verdict: "waiting", next: "wait", continues: true },
    })
    let interrupted = true
    now = () => {
      if (interrupted) {
        interrupted = false
        return Promise.reject(new Error("refresh"))
      }
      return Promise.resolve(remaining)
    }
    answer = () => Promise.resolve({ plan: waiting })
    startInstall(job, { ...reviewed, steps: [...reviewed.steps, next] })
    await settled()
    expect(installOf(installs.get(), job.id)?.plan).toEqual(remaining)
    expect(installOf(installs.get(), job.id)?.error).toBeUndefined()
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall(job, remaining)
    await settled()
    expect(applied.map((r) => r.step.id)).toEqual(["velero/velero", "velero/location"])
  })

  test("a slow setup keeps polling when the next read recovers", async () => {
    const waiting = plan(false, "waiting")
    const done = plan(true)
    now = () => {
      now = () => {
        now = () => Promise.resolve(done)
        return Promise.resolve(waiting)
      }
      return Promise.reject(new Error("offline"))
    }
    startInstall(job, waiting)
    await settled()
    expect(installOf(installs.get(), job.id)?.plan).toEqual(done)
    expect(applied).toEqual([])
  })

  test("a running install is not dismissed or started twice", () => {
    answer = () => new Promise(() => undefined)
    startInstall(job, reviewed)
    startInstall(job, reviewed)
    dismissInstall("velero")
    expect(applied).toHaveLength(1)
    expect(isRunning(installOf(installs.get(), "velero"))).toBe(true)
  })
})

describe("the tab driving a retry", () => {
  const retry = componentPlan({
    progress: {
      component: job.id,
      action: "install",
      verdict: "failedAndTryingAgain",
      release: "velero/velero",
      next: "changeSettings",
      continues: true,
    },
  })
  const location = {
    ...reviewed.steps[0],
    id: "velero/location",
    release: "location",
    writes: [{ ...chart, name: "location", takeOver: false }],
  }
  const both = { ...reviewed, steps: [...reviewed.steps, location] }
  const remaining = componentPlan({ next: location.id, steps: [...plan(true).steps, location] })
  const poll = async () => {
    jest.advanceTimersByTime(3_000)
    await setImmediate()
  }

  beforeEach(() => {
    jest.useFakeTimers()
    installs.set([])
    applied.length = 0
    read.length = 0
    answer = () => Promise.resolve({ plan: retry })
  })
  afterEach(() => {
    installs.set([])
    jest.useRealTimers()
  })

  test("a retry resumes the reviewed steps even after a failed read between attempts", async () => {
    now = () => {
      now = () => Promise.resolve({ ...retry, progress: { ...retry.progress, verdict: "failed" } })
      return Promise.reject(new Error("offline"))
    }
    startInstall(job, both)
    await setImmediate()
    await poll()
    now = () => Promise.resolve(remaining)
    answer = () => Promise.resolve({ plan: plan(true) })
    await poll()
    await poll()
    expect(applied.map((r) => r.step)).toEqual([
      { id: "velero/velero", writes: [chart] },
      { id: location.id, writes: [{ ...chart, name: "location" }] },
    ])
    expect(installOf(installs.get(), job.id)?.plan?.done).toBe(true)
  })

  test("a replacement owns the result even if the old read returns another reviewed step", async () => {
    let release!: (plan: Schemas.ComponentPlan) => void
    now = () =>
      new Promise((resolve) => {
        release = resolve
      })
    startInstall(job, both)
    await setImmediate()
    await poll()
    expect(release).toBeDefined()
    answer = () => Promise.resolve({ plan: plan(true) })
    startInstall({ ...job, values: {} }, reviewed)
    await setImmediate()
    const replacement = installOf(installs.get(), job.id)
    expect(replacement?.plan?.done).toBe(true)
    release(remaining)
    await setImmediate()
    await poll()
    expect(installOf(installs.get(), job.id)).toBe(replacement)
    expect(applied.map((r) => r.values)).toEqual([job.values, {}])
  })

  for (const due of [reviewed, remaining]) {
    test(`does not send a repeated or unreviewed step (${due.next})`, async () => {
      answer = () => Promise.resolve({ plan: due })
      startInstall(job, reviewed)
      await setImmediate()
      await poll()
      expect(applied.map((r) => r.step.id)).toEqual(["velero/velero"])
      expect(isRunning(installOf(installs.get(), job.id))).toBe(false)
    })
  }
})
