import { expect, test } from "bun:test"

import { toProblem, type Schemas } from "@/api/client"
import { editing, nextBar, type Bar, type BarEvent } from "@/model/draft-apply"

const service = { kind: "Deployment", name: "web" } as const
const scale: Schemas.Change = { op: "scale", workload: service, replicas: 3 }
const edited = { type: "edited", pending: true, changes: [scale] } as const
const planning = nextBar(editing, { type: "submitted" })
const applying = nextBar(planning, { type: "confirmed" })
const undo = () => {}
const applied = {
  type: "applied",
  service,
  since: 100,
  undo,
  notify: () => {},
  rollouts: [{ workload: service, actions: ["roll"], downtime: false }],
} satisfies BarEvent

function read(bar: Bar, status: Schemas.RolloutStatus, dataUpdatedAt = 100) {
  return nextBar(bar, {
    type: "rolloutRead",
    dataUpdatedAt,
    rollout: {
      workload: service,
      status,
      id: "web-2",
      message: { key: `rollout.${status}` },
      desired: 3,
      old: 0,
      updated: 3,
      updatedReady: 3,
      errors: [],
      evidence: [],
    },
  })
}

test("a refusal belongs to the submitted edits until a change or a retry", () => {
  const problem = toProblem("refused")
  const refused = nextBar(planning, { type: "refused", problem, submitted: [scale] })
  expect(nextBar(refused, edited)).toMatchObject({ phase: "editing", refusal: { problem } })
  expect(nextBar(refused, { ...edited, changes: [{ ...scale, replicas: 4 }] })).toEqual(editing)
  expect(nextBar(refused, { ...edited, pending: false, changes: [] })).toEqual(editing)
  expect(nextBar(refused, { type: "submitted" })).toEqual({ phase: "planning" })
})

test("review returns to editing and confirmation from Details starts the same apply", () => {
  expect(nextBar(planning, { type: "review" })).toEqual(editing)
  expect(nextBar(editing, { type: "confirmed" })).toEqual({ phase: "applying" })
  expect(nextBar(applying, { type: "failed" })).toEqual(editing)
})

test("an edit waits through planning and applying, then takes precedence over the result", () => {
  expect(nextBar(planning, edited).phase).toBe("planning")
  expect(nextBar(applying, edited).phase).toBe("applying")
  const replacing = nextBar(applying, applied)
  const draft = nextBar(replacing, edited)
  expect(draft).toEqual(editing)
  expect(read(draft, "done")).toEqual(editing)
  expect(nextBar(read(replacing, "stuck"), edited)).toEqual(editing)
  expect(nextBar(read(replacing, "done"), { ...edited, changes: [] })).toEqual(editing)
})

test("only a replacement of this service waits for readiness", () => {
  const other = { ...service, kind: "StatefulSet" } as const
  const result = nextBar(applying, {
    ...applied,
    rollouts: [
      { workload: other, actions: ["roll"], downtime: false },
      { workload: service, actions: ["scale"], downtime: false },
    ],
  })
  expect(result).toEqual({ phase: "applied", undo })
  expect(nextBar(result, { type: "dismissed" })).toEqual(editing)
})

test("a previous release cannot finish a replacement and a stuck one can still finish", () => {
  const replacing = nextBar(applying, applied)
  expect(replacing).toMatchObject({ phase: "replacing", notify: applied.notify })
  expect(read(replacing, "done", 99)).toEqual(replacing)
  expect(read(replacing, "stuck", 99)).toEqual(replacing)
  const failed = read(replacing, "stuck")
  expect(failed).toMatchObject({ phase: "failed", undo, rollout: { status: "stuck" } })
  expect(read(failed, "progressing")).toEqual(failed)
  expect(read(failed, "done")).toEqual({ phase: "applied", undo })
  expect(read(nextBar(failed, { type: "dismissed" }), "done")).toEqual(editing)
})
