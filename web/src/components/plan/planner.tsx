// A toast's "Review again" uses the page's dialog while the page is mounted, else the shell's
// (`PlanFallback` in fallback.tsx).
import { useNavigate, type LinkProps } from "@tanstack/react-router"
import { lazy, Suspense, useEffect, useRef, useState } from "react"
import { toast } from "sonner"

import { toProblem, type Problem, type Schemas } from "@/api/client"
import { useDraft } from "@/components/plan/draft"
import { fallback, next, type Open } from "@/components/plan/fallback"
import { PlanDialogPending, PlanStepPending, usePreloadPlan } from "@/components/plan/pending"
import type { Reviewed } from "@/components/plan/replan"
import { useI18n, useT } from "@/i18n"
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
  summary?: { lines: string[]; action: string }
  /** No toast once applied: what follows (a terminal opening) shows it. */
  quiet?: boolean
  /** Where the toast's View goes, when the changes do not say. */
  view?: string
  /** What the person ticks to confirm, in place of typing a name; `kept` when the data of the disks it
   * deletes stays. */
  tick?: (kept: boolean) => string
  /** Something to do first, offered beside the apply. */
  first?: { label: string; onClick: () => void }
  /** The form that made the ask, when the apply should say so. */
  via?: Schemas.Via
}

/** For a plan of objects written as YAML. */
export interface PlanHooks {
  /** Where in the YAML a refusal points, in words. */
  where?: (at: Schemas.ProblemAt) => string
  /** An apply refused after it created some of the objects. */
  onPartial?: (problem: Problem, targets: Schemas.PlanTarget[]) => void
  /** The person confirmed the plan, and its apply starts. */
  onConfirmed?: () => void
  /** An apply that did not write everything it was asked to. */
  onFailed?: () => void
}

/** The plan on screen, and how to show one again: here while mounted, else in the shell's. */
function useOpenPlan(project: string) {
  const [open, setOpen] = useState<Open | null>(null)
  const [refusal, setRefusal] = useState<Problem | undefined>(undefined)
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])
  const show = (ask: PlanAsk, reviewed?: Reviewed) => {
    setRefusal(undefined)
    setOpen(next(project, ask, reviewed))
  }
  const reopen = (ask: PlanAsk, reviewed?: Reviewed) =>
    mounted.current ? show(ask, reviewed) : fallback.open(project, ask, reviewed)
  return { open, setOpen, refusal, setRefusal, show, reopen }
}

/** Inside a service's Configure page, an edit waits in its draft instead; `direct` plans at once. */
export function usePlanner(
  project: string,
  onApplied?: () => void,
  direct = false,
  hooks: PlanHooks = {},
) {
  const draft = useDraft()
  usePreloadPlan()
  const { open, setOpen, refusal, setRefusal, show, reopen } = useOpenPlan(project)
  /** True when the ask waits in the draft instead of opening the dialog. */
  const plan = (ask: PlanAsk): boolean => {
    if (!direct && draft?.stage(ask)) return true
    show(ask)
    return false
  }
  const dialog = open ? (
    <Suspense fallback={<PlanDialogPending title={open.ask.title} onClose={() => setOpen(null)} />}>
      <PlanDialog
        key={open.attempt}
        project={project}
        ask={open.ask}
        reviewed={open.reviewed}
        onClose={() => setOpen(null)}
        onApplied={onApplied}
        reopen={reopen}
        onRefused={setRefusal}
        hooks={hooks}
      />
    </Suspense>
  ) : null
  const close = () => setOpen(null)
  return { plan, reopen, close, dialog, fields: refusal?.fields ?? [], refusal }
}

/** Plans the changes a draft endpoint builds. A refused draft shows as a toast. */
export function useDraftPlanner(project: string, onApplied?: () => void) {
  const t = useT()
  const { locale } = useI18n()
  const planner = usePlanner(project, onApplied)
  const ask = (request: Promise<Schemas.Draft>, plan: Omit<PlanAsk, "changes">) => {
    void request
      .then(({ changes }) => planner.plan({ ...plan, changes }))
      .catch((error: unknown) => {
        const text = problemText(t, locale, toProblem(error))
        toast.error(text.headline, { description: text.why ?? text.fix })
      })
  }
  return { ...planner, ask }
}

/** The plan step of a form that creates something, and opens `link` once it is applied. */
export function useCreateStep(project: string, onDone: () => void, link: LinkProps) {
  const navigate = useNavigate()
  return usePlanStep(project, onDone, () => void navigate(link))
}

/** A plan shown as a drawer's second step (`PlanDrawer`), not a dialog over it. Once the apply
 * starts the step closes and `onDone` runs, which usually closes the drawer. */
export function usePlanStep(
  project: string,
  onDone: () => void,
  onApplied?: () => void,
  onFailed?: () => void,
) {
  const { open, setOpen, refusal, setRefusal, show, reopen } = useOpenPlan(project)
  usePreloadPlan()
  const [footer, setFooter] = useState<HTMLElement | null>(null)
  const plan = (ask: PlanAsk) => show(ask)
  const view = open ? (
    <Suspense fallback={<PlanStepPending />}>
      <PlanStep
        key={open.attempt}
        project={project}
        ask={open.ask}
        reviewed={open.reviewed}
        footer={footer}
        onClose={() => setOpen(null)}
        onConfirmed={() => {
          setOpen(null)
          onDone()
        }}
        onApplied={onApplied}
        reopen={reopen}
        onRefused={setRefusal}
        hooks={{ onFailed }}
      />
    </Suspense>
  ) : null
  return {
    plan,
    view,
    asked: open?.ask,
    footerRef: setFooter,
    fields: refusal?.fields ?? [],
  }
}

export type PlanStepState = ReturnType<typeof usePlanStep>
