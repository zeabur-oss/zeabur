import type { Problem, Schemas } from "@/api/client"

type Undo = () => void
type Refusal = { problem: Problem; submitted: readonly Schemas.Change[] }

export type Bar =
  | { phase: "editing"; refusal?: Refusal }
  | { phase: "planning" }
  | { phase: "applying" }
  | { phase: "replacing"; since: number; undo?: Undo; notify: () => void }
  | { phase: "applied"; undo?: Undo }
  | { phase: "failed"; since: number; undo?: Undo; rollout: Schemas.RolloutProgress }

export const editing = { phase: "editing" } as const

interface RolloutRead {
  dataUpdatedAt: number
  rollout?: Schemas.RolloutProgress
}

export type BarEvent =
  | { type: "edited"; pending: boolean; changes: readonly Schemas.Change[] }
  | { type: "submitted" }
  | { type: "review" }
  | { type: "confirmed" }
  | { type: "failed" }
  | ({ type: "refused" } & Refusal)
  | {
      type: "applied"
      service: Schemas.WorkloadRef
      rollouts: Schemas.Rollout[]
      since: number
      undo?: Undo
      notify: () => void
    }
  | ({ type: "rolloutRead" } & RolloutRead)
  | { type: "dismissed" }

function edited(bar: Bar, { pending, changes }: Extract<BarEvent, { type: "edited" }>): Bar {
  if (bar.phase === "planning" || bar.phase === "applying") return bar
  if (bar.phase !== "editing") return pending ? editing : bar
  const before = bar.refusal?.submitted
  if (!before) return bar
  return before.length === changes.length && before.every((change, i) => change === changes[i])
    ? bar
    : editing
}

function applied({
  service,
  rollouts,
  since,
  undo,
  notify,
}: Extract<BarEvent, { type: "applied" }>): Bar {
  const replaces = rollouts.some(
    ({ workload, actions }) =>
      workload.kind === service.kind && workload.name === service.name && actions.includes("roll"),
  )
  return replaces ? { phase: "replacing", since, undo, notify } : { phase: "applied", undo }
}

// The cache can still describe the previous release.
export function currentRollout(bar: Bar, read: RolloutRead) {
  return "since" in bar && read.dataUpdatedAt >= bar.since ? read.rollout : undefined
}

function rolloutRead(bar: Bar, read: RolloutRead): Bar {
  if (!("since" in bar)) return bar
  const rollout = currentRollout(bar, read)
  if (rollout?.status === "done") return { phase: "applied", undo: bar.undo }
  if (rollout?.status !== "stuck") return bar
  if (bar.phase === "failed" && bar.rollout === rollout) return bar
  return { phase: "failed", since: bar.since, undo: bar.undo, rollout }
}

export function nextBar(bar: Bar, event: BarEvent): Bar {
  switch (event.type) {
    case "edited":
      return edited(bar, event)
    case "submitted":
      return bar.phase === "editing" ? { phase: "planning" } : bar
    case "confirmed":
      return { phase: "applying" }
    case "refused":
      return { phase: "editing", refusal: { problem: event.problem, submitted: event.submitted } }
    case "applied":
      return applied(event)
    case "rolloutRead":
      return rolloutRead(bar, event)
    case "review":
    case "failed":
    case "dismissed":
      return editing
  }
}
