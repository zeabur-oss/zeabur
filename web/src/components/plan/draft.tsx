import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useEffectEvent,
  useState,
  type ReactNode,
} from "react"

import type { Schemas } from "@/api/client"
import type { PlanAsk } from "@/components/plan/planner"
import { useT, type Translate } from "@/i18n"
import { draftable, dropChanges, editCount, leftAfter, mergeChanges, partOf } from "@/model/draft"
import type { DraftPart } from "@/lib/page-places"

/** Which staged changes a form's edits stand in for: these ops, of this workload (and probe). */
interface Scope {
  ops: Schemas.Change["op"][]
  workload: Schemas.WorkloadRef
  probe?: Schemas.ProbeKind
}

/** An edit in a few words, for the bar. */
export interface SaidEdit {
  name: string
  /** What it becomes: `1.4.2 → 1.5.0`. */
  value?: string
}

export const saidEdit = (name: string, before: string, after: string): SaidEdit => ({
  name,
  value: `${before} → ${after}`,
})

export const saidSwitch = (t: Translate, name: string, on: boolean) =>
  saidEdit(name, t(on ? "common.off" : "common.on"), t(on ? "common.on" : "common.off"))

/** A form's edits as typed, which stand in for the staged changes in its scope. */
export interface Held {
  changes: Schemas.Change[]
  scope: Scope
  /** The part they belong to, when their ops do not say. */
  part?: DraftPart
  /** Why they cannot be saved yet. */
  blocked?: string
  /** Each edit in words. */
  said?: SaidEdit[]
  /** Sentences for the plan that the changes cannot say themselves. */
  notes?: string[]
  /** These edits are applied: the form keeps only what was typed since. */
  applied: () => void
}

export function covers(scope: Scope, change: Schemas.Change): boolean {
  if (!scope.ops.includes(change.op)) return false
  const workload = "workload" in change ? change.workload : undefined
  if (workload && (workload.kind !== scope.workload.kind || workload.name !== scope.workload.name))
    return false
  return scope.probe === undefined || (change.op === "probe" && change.probe === scope.probe)
}

export interface Draft {
  changes: Schemas.Change[]
  count: number
  parts: DraftPart[]
  /** The edits in words, and the parts whose edits have none. */
  said: SaidEdit[]
  unsaid: DraftPart[]
  /** Changes when the draft is discarded, so forms start again from the cluster. */
  generation: number
  /** Whether the ask waited in the draft; otherwise the caller plans it at once. */
  stage: (ask: PlanAsk) => boolean
  /** Takes staged changes back out. */
  unstage: (changes: Schemas.Change[]) => void
  discard: () => void
  /** The changes of this draft are applied; edits made since it was reviewed stay. */
  applied: () => void
  /** Why the held edits cannot be saved yet, the first form's reason. */
  blocked?: string
  /** The held edits' sentences for the plan. */
  notes: string[]
  /** Sets or clears one form's held edits; stable across renders. */
  hold: (key: string, held: Held | undefined) => void
  /** The staged changes with the held ones in place of those they cover. */
  withHeld: () => Schemas.Change[]
}

const DraftContext = createContext<Draft | null>(null)

export const useDraft = () => useContext(DraftContext)

export function useDraftState(): Draft {
  const [changes, setChanges] = useState<Schemas.Change[]>([])
  const [generation, setGeneration] = useState(0)
  const [holds, setHolds] = useState<Record<string, Held>>({})
  const hold = useCallback(
    (key: string, held: Held | undefined) =>
      setHolds((previous) => {
        if (!held && !(key in previous)) return previous
        const next = { ...previous }
        if (held) next[key] = held
        else delete next[key]
        return next
      }),
    [],
  )
  const held = Object.values(holds)
  const kept = changes.filter((c) => !held.some((h) => covers(h.scope, c)))
  // An `edit` merges into the object as it was read, so it goes before changes of the same object
  // that it would undo.
  const withHeld = () =>
    [...kept, ...held.flatMap((h) => h.changes)].toSorted(
      (a, b) => Number(b.op === "edit") - Number(a.op === "edit"),
    )
  const partsIn = (forms: Held[]) => [
    ...new Set(
      [
        ...kept.map(partOf),
        ...forms.flatMap((h) => h.changes.map((c) => h.part ?? partOf(c))),
      ].filter((p): p is DraftPart => p !== undefined),
    ),
  ]
  return {
    changes,
    // Unfinished input still needs a prompt before leaving.
    count:
      editCount(kept) +
      held.reduce(
        (n, h) => n + (h.changes.length || h.blocked ? Math.max(editCount(h.changes), 1) : 0),
        0,
      ),
    parts: partsIn(held),
    said: held.flatMap((h) => h.said ?? []),
    unsaid: partsIn(held.filter((h) => !h.said)),
    generation,
    stage: (ask) => {
      if (!draftable(ask.changes)) return false
      setChanges((staged) => mergeChanges(staged, ask.changes))
      return true
    },
    unstage: (dropped) => setChanges((staged) => dropChanges(staged, dropped)),
    discard: () => {
      setHolds({})
      setChanges([])
      setGeneration((g) => g + 1)
    },
    applied: () => {
      setChanges((staged) => leftAfter(staged, changes))
      // Drop the submitted edits before the forms report their next values.
      setHolds((current) =>
        Object.fromEntries(Object.entries(current).filter(([key, value]) => value !== holds[key])),
      )
      for (const { applied } of held) applied()
    },
    blocked: held.find((h) => h.blocked)?.blocked,
    notes: held.flatMap((h) => h.notes ?? []),
    hold,
    withHeld,
  }
}

/** Holds a form's edits in the draft while it is mounted; `key` names the form. */
export function useHold(key: string, held: Held | undefined) {
  const hold = useDraft()?.hold
  const value = JSON.stringify(held ?? null)
  const send = useEffectEvent(() => hold?.(key, held))
  useEffect(() => send(), [hold, key, value])
  useEffect(() => () => hold?.(key, undefined), [hold, key])
}

export function DraftProvider({ draft, children }: { draft: Draft; children: ReactNode }) {
  return <DraftContext value={draft}>{children}</DraftContext>
}

/** "Add to changes" where edits wait in a draft, else "Review changes". */
export function ReviewWord() {
  const t = useT()
  return useDraft() ? t("draft.add") : t("edit.review")
}
