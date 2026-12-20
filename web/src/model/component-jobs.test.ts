import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { anyEnded, jobKey, jobShare, shownJobs } from "@/model/component-jobs"

const step = (step: Schemas.JobStepName, state: Schemas.JobStepState): Schemas.JobStep => ({
  step,
  state,
  output: [],
})

const job = (change: Partial<Schemas.ComponentJob> = {}): Schemas.ComponentJob => ({
  component: "cert-manager",
  name: "component-cert-manager",
  catalogVersion: "0.8.0",
  createdAt: "2026-12-21T01:00:00Z",
  state: "running",
  releases: [
    {
      name: "cert-manager",
      kind: "helm",
      namespace: "cert-manager",
      objects: [],
      steps: [step("pull", "done"), step("upgrade", "running"), step("wait", "pending")],
    },
  ],
  ...change,
})

describe("component jobs", () => {
  test("a running step counts as half of a step", () => {
    expect(jobShare(job())).toBeCloseTo(1.5 / 3)
    expect(jobShare(job({ state: "succeeded" }))).toBe(1)
  })

  test("a page shows Jobs that run or failed, and those that succeeded since it opened, until closed", () => {
    const opened = Date.parse("2026-12-21T02:00:00Z")
    const failed = job({ state: "failed", finishedAt: "2026-12-21T01:30:00Z" })
    const before = job({ state: "succeeded", finishedAt: "2026-12-21T01:30:00Z" })
    const after = job({ state: "succeeded", finishedAt: "2026-12-21T02:10:00Z" })
    expect(shownJobs([job()], opened, new Set())).toHaveLength(1)
    expect(shownJobs([failed], opened, new Set())).toEqual([failed])
    expect(shownJobs([before], opened, new Set())).toEqual([])
    expect(shownJobs([after], opened, new Set())).toEqual([after])
    expect(shownJobs([after, failed], opened, new Set([jobKey(after), jobKey(failed)]))).toEqual([])
  })
})

describe("A Job that ended", () => {
  test("is seen when a run that ran has a state", () => {
    expect(anyEnded([job()], [job({ state: "succeeded" })])).toBe(true)
    expect(anyEnded([job()], [job({ state: "failed" })])).toBe(true)
  })
  test("is seen when it ended before it was first seen", () => {
    expect(anyEnded([], [job({ state: "succeeded" })])).toBe(true)
    expect(anyEnded([job()], [job({ createdAt: "2026-12-21T02:00:00Z", state: "failed" })])).toBe(
      true,
    )
  })
  test("is not a run still running, nor one seen ended before", () => {
    expect(anyEnded([job()], [job()])).toBe(false)
    expect(anyEnded([job({ state: "failed" })], [job({ state: "failed" })])).toBe(false)
  })
})
