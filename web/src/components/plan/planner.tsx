// A toast's "Review again" uses the page's dialog while the page is mounted, else the shell's
// (`PlanFallback` in fallback.tsx).
import { lazy, Suspense, useEffect, useRef, useState } from "react"
import { toast } from "sonner"

import { toProblem, type Problem, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { useApplyReviewed } from "@/components/plan/apply-reviewed"
import { useDraft } from "@/components/plan/draft"
import {
  afterOf,
  fallback,
  next,
  type After,
  type OnApplied,
  type Open,
} from "@/components/plan/shell"
import { PlanDialogPending, PlanStepPending, usePreloadPlan } from "@/components/plan/pending"
import type { Summary } from "@/components/plan/describe"
import type { Reviewed } from "@/components/plan/replan"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { asksMore } from "@/model/decision"
import type { Skipped } from "@/model/managed"
import { problemText } from "@/model/problem"

const PlanDialog = lazy(() =>
  import("@/components/plan/plan-dialog").then((m) => ({ default: m.PlanDialog })),
)
const PlanStep = lazy(() =>
  import("@/components/plan/plan-dialog").then((m) => ({ default: m.PlanStep })),
)

export interface PlanAsk {
  title: string
  changes: Schemas.Change[]
  /** When the changes do not name it (a ConfigMap, a route, a policy). */
  service?: Schemas.WorkloadRef
  /** Services the changes leave out because another tool manages them. */
  skipped?: Skipped[]
  /** Sentences the changes cannot say themselves. */
  notes?: string[]
  /** A form's own words when its changes are only the means (`Asked.summary`). */
  summary?: Summary
  /** No toast once applied: what follows (a terminal opening) shows it. */
  quiet?: boolean
  /** Where the toast's View goes, when the changes do not say. */
  view?: string
  /** Something to do first, offered beside the data that goes. */
  first?: { label: string; onClick: () => void }
  /** What the form itself says will happen, so the server need not ask about it. */
  says?: Schemas.AskReason[]
  /** Show the plan before anything is applied, also when the server need not ask. */
  details?: boolean
  /** The same, from its YAML. */
  yaml?: boolean
  /** The form that made the ask, when the apply should say so. */
  via?: Schemas.Via
}

/** What the page does during an apply. */
export interface PlanHooks {
  /** Where in the YAML a refusal points, in words. */
  where?: (at: Schemas.ProblemAt) => string
  /** The person confirmed the plan, and its apply starts. */
  onConfirmed?: () => void
  /** An apply that did not write everything it was asked to. */
  onFailed?: (problem: Problem) => void
  /** Show the outcome on the page while it is open. */
  inline?: {
    here: () => boolean
    refused: (problem: Problem) => void
    applied: (
      plan: Schemas.PlanResponse,
      undo: (() => void) | undefined,
      notify: () => void,
    ) => void
  }
}

/** The plan on screen, and how to show one again: here while mounted, else in the shell's. What
 * follows it is what the page asked for then, also when the page has changed or gone since. */
function useOpenPlan(project: string, after: After) {
  const t = useT()
  const [open, setOpen] = useState<Open | null>(null)
  const [refusal, setRefusal] = useState<Problem | undefined>(undefined)
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const show = (ask: PlanAsk, reviewed?: Reviewed, follows = after) => {
    setRefusal(undefined)
    setOpen(next(project, ask, reviewed, follows))
  }
  const again = (
    ask: PlanAsk,
    reviewed?: Reviewed,
    initial?: Schemas.PlanResponse,
    follows = open ? afterOf(open) : after,
  ) => {
    const options = { ...follows, initial }
    if (mounted.current) show(ask, reviewed, options)
    else fallback.open(project, ask, reviewed, options)
  }
  const apply = useApplyReviewed(project, again)
  const [planning, setPlanning] = useState(false)
  /** Plans the ask, then applies it where the server says so, else shows it. Returns why the plan
   * was refused, if it was. */
  const send = async (ask: PlanAsk, follows = after): Promise<Problem | undefined> => {
    if (planning) return undefined
    setRefusal(undefined)
    setPlanning(true)
    const id = toast.loading(t("plan.planning"), { description: ask.title })
    try {
      const plan = await zeabur.planProject(project, { changes: ask.changes })
      // Only the page knows which services it left out.
      if (ask.skipped?.length || asksMore(plan.decision, ask.says)) {
        toast.dismiss(id)
        again(ask, undefined, plan, follows)
      } else await apply(ask, plan, follows, id)
    } catch (error) {
      toast.dismiss(id)
      return toProblem(error)
    } finally {
      setPlanning(false)
    }
    return undefined
  }
  /** `send`, with a refusal shown in the dialog. */
  const plan = (ask: PlanAsk, follows = after) => {
    if (ask.yaml || ask.details) show(ask, undefined, follows)
    else
      void send(ask, follows).then((problem) => {
        if (problem) again(ask, undefined, undefined, follows)
      })
  }
  return { open, setOpen, refusal, setRefusal, again, send, plan, planning }
}

/** Inside a service's Configure page, an edit waits in its draft instead; `direct` plans at once. */
export function usePlanner(
  project: string,
  onApplied?: OnApplied,
  direct = false,
  hooks: PlanHooks = {},
) {
  const draft = useDraft()
  usePreloadPlan()
  const opened = useOpenPlan(project, { onApplied, hooks })
  const { open, setOpen, refusal, setRefusal, again, send, planning } = opened
  /** True when the ask waits in the draft. `follows` is for what the
   * page knows only as it asks: `onApplied` and `hooks` do not see a state set in the same step. */
  const plan = (ask: PlanAsk, follows?: After): boolean => {
    if (!direct && draft?.stage(ask)) return true
    opened.plan(ask, follows)
    return false
  }
  const dialog = open ? (
    <Suspense fallback={<PlanDialogPending title={open.ask.title} onClose={() => setOpen(null)} />}>
      <PlanDialog
        key={open.attempt}
        open={open}
        onClose={() => setOpen(null)}
        reopen={again}
        onRefused={open.hooks?.inline?.refused ?? setRefusal}
      />
    </Suspense>
  ) : null
  const close = () => setOpen(null)
  return {
    plan,
    send,
    planning,
    reopen: again,
    close,
    dialog,
    fields: refusal?.fields ?? [],
    refusal,
  }
}

/** Says as a toast why the changes to plan could not be read. */
export const toastRefusal = (t: Translate, locale: Locale) => (error: unknown) => {
  const text = problemText(t, locale, toProblem(error))
  toast.error(text.headline, { description: text.why ?? text.fix })
}

/** Plans the changes a draft endpoint builds. A refused draft shows as a toast. */
export function useDraftPlanner(project: string, onApplied?: OnApplied) {
  const t = useT()
  const { locale } = useI18n()
  const planner = usePlanner(project, onApplied)
  const ask = (request: Promise<Schemas.Draft>, plan: Omit<PlanAsk, "changes">) => {
    void request
      .then(({ changes }) => planner.plan({ ...plan, changes }))
      .catch(toastRefusal(t, locale))
  }
  return { ...planner, ask }
}

/** A drawer's form: its plan is applied at once, or shows as the drawer's second step (`PlanDrawer`)
 * when the server asks. Once the apply starts `onDone` runs, which usually closes the drawer. */
export function usePlanStep(
  project: string,
  onDone: () => void,
  onApplied?: OnApplied,
  onFailed?: () => void,
) {
  const { open, setOpen, refusal, setRefusal, again, plan, planning } = useOpenPlan(project, {
    onApplied,
    hooks: { onFailed, onConfirmed: onDone },
  })
  usePreloadPlan()
  const [footer, setFooter] = useState<HTMLElement | null>(null)
  const view = open ? (
    <Suspense fallback={<PlanStepPending />}>
      <PlanStep
        key={open.attempt}
        open={open}
        footer={footer}
        onClose={() => setOpen(null)}
        reopen={again}
        onRefused={setRefusal}
      />
    </Suspense>
  ) : null
  return {
    plan,
    planning,
    view,
    asked: open?.ask,
    footerRef: setFooter,
    fields: refusal?.fields ?? [],
  }
}

export type PlanStepState = ReturnType<typeof usePlanStep>
