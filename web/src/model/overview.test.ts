import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { explainedBy, overviewOf } from "@/model/overview"
import type { Event } from "@/model/service"

type Diagnosis = Schemas.Diagnosis
type Rollout = Schemas.RolloutProgress

const diagnosis = (
  kind: Diagnosis["kind"],
  cause: string,
  more: Partial<Diagnosis> = {},
): Diagnosis => ({
  kind,
  cause: { key: `diagnosis.${kind}.cause.${cause}` },
  why: { key: "w" },
  fix: { key: "f" },
  evidence: [],
  fault: { layer: "configuration", fixer: "you" },
  pods: [],
  remedy: "readEvents",
  severity: "fail",
  ...more,
})

const imagePull = diagnosis("imagePull", "notFound", {
  pods: ["web-1"],
  evidence: [{ kind: "Event", name: "b1" }],
})

const event = (name: string, reason: string, pod: string, type = "Warning"): Event => ({
  id: `projects/blog/events/${name}`,
  origin: { kind: "Event", name },
  regarding: { kind: "Pod", name: pod },
  reason,
  note: "",
  count: 1,
  type,
})

const rollout = (more: Partial<Rollout>): Rollout => ({
  id: "r",
  workload: { kind: "Deployment", name: "web" },
  status: "progressing",
  message: { key: "rollout.progressing" },
  desired: 1,
  updated: 1,
  updatedReady: 0,
  old: 1,
  revision: 5,
  evidence: [],
  errors: [],
  ...more,
})

describe("a rollout on the overview", () => {
  const shown = (r: Rollout | undefined, diagnoses: Diagnosis[] = []) =>
    overviewOf(diagnoses, r, []).rollout

  test("gets a card only while it moves by itself", () => {
    expect(shown(rollout({}))).toStrictEqual({ as: "card" })
    expect(shown(rollout({ status: "done" }))).toStrictEqual({ as: "none" })
    expect(shown(rollout({ desired: 0 }))).toStrictEqual({ as: "none" })
    expect(shown(undefined)).toStrictEqual({ as: "none" })
  })

  test("joins the cause it waits on, and is stuck when the server says so", () => {
    expect(shown(rollout({}), [imagePull])).toStrictEqual({ as: "line", label: "waits" })
    expect(shown(rollout({ status: "stuck" }), [imagePull])).toStrictEqual({
      as: "line",
      label: "stuck",
    })
  })

  test("of a StatefulSet or DaemonSet is never a stuck Deployment", () => {
    for (const kind of ["StatefulSet", "DaemonSet"] as const) {
      const workload = { kind, name: "db" }
      const notReady = rollout({ workload, status: "stuck", reason: "notReady" })
      expect(shown(notReady, [imagePull])).toStrictEqual({ as: "line", label: "notReady" })
      const crashing = rollout({ workload, status: "stuck", reason: "crashLoop" })
      expect(shown(crashing, [imagePull])).toStrictEqual({ as: "line", label: "waits" })
    }
  })

  test("says nothing of its own when no release is under way", () => {
    const settled = rollout({ old: 0, updated: 1 })
    expect(shown(settled, [imagePull])).toStrictEqual({ as: "none" })
    expect(shown(rollout({ revision: null }), [imagePull])).toStrictEqual({ as: "none" })
  })
})

describe("warnings on the overview", () => {
  test("leave out what a diagnosis explains", () => {
    const backOff = event("b2", "BackOff", "web-1")
    const failed = event("b1", "Failed", "web-1")
    const other = event("x", "BackOff", "web-2")
    const normal = event("n", "Pulled", "web-1", "Normal")
    const o = overviewOf([imagePull], undefined, [backOff, failed, other, normal])
    expect(o.warnings).toStrictEqual([other])
  })

  test("leave out what a failed run explains on its Job", () => {
    const runFailed = diagnosis("runFailed", "exitCode", {
      pods: ["run-1-abc"],
      evidence: [{ kind: "Job", name: "run-1", fieldPath: "status.conditions[type=Failed]" }],
    })
    const gaveUp: Event = {
      ...event("i1", "BackoffLimitExceeded", "x"),
      regarding: { kind: "Job", name: "run-1" },
    }
    expect(explainedBy(gaveUp, [runFailed])).toBe(true)
    expect(explainedBy({ ...gaveUp, reason: "SuccessfulCreate" }, [runFailed])).toBe(false)
  })
})
