import { memo, useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react"
import { Button } from "@zeabur-oss/design-system/components/button"
import { DraftBar } from "@zeabur-oss/design-system/components/draft-bar"
import { usePresence } from "@zeabur-oss/design-system/components/presence"

import { toProblem, type Problem, type Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { planProject } from "@/api/zeabur"
import { useApplyReviewed } from "@/components/plan/apply-reviewed"
import { describe } from "@/components/plan/describe"
import type { Draft } from "@/components/plan/draft"
import { DraftEdits } from "@/components/plan/draft-edits"
import { describeDraft, useDraftEffect } from "@/components/plan/draft-words"
import { failureOf } from "@/components/plan/failure"
import { toastRefusal, usePlanner, type PlanAsk, type PlanHooks } from "@/components/plan/planner"
import { useI18n, useSentence, useT } from "@/i18n"
import { needsDraftReview } from "@/model/draft-review"
import type { Service } from "@/model/service"
import { useGoBack, useRollout } from "@/routes/service/standing"
import { Progress, RollBack } from "@/routes/service/status-card"

type Undo = () => void
type Bar =
  | { phase: "editing"; refusal?: Problem; submitted?: Schemas.Change[] }
  | { phase: "planning" }
  | { phase: "applying" }
  | { phase: "replacing"; since: number; undo?: Undo; notify: () => void }
  | { phase: "applied"; undo?: Undo }
  | { phase: "failed"; since: number; undo?: Undo; rollout: Schemas.RolloutProgress }

interface Props {
  project: string
  service: Service
  draft: Draft
  onTab: (tab: "overview" | "logs") => void
}

const editing = { phase: "editing" } as const

function useDraftApply({ project, service, draft }: Props) {
  const t = useT()
  const { locale } = useI18n()
  const [bar, setBar] = useState<Bar>(editing)
  const effect = useDraftEffect(project, service, draft)
  const mounted = useRef(false)
  const leave = useEffectEvent(() => {
    if (bar.phase === "replacing") bar.notify()
  })
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      leave()
    }
  }, [])
  const ask: PlanAsk = {
    title: t("draft.title", service.name),
    changes: draft.withHeld(),
    notes: draft.notes.length ? draft.notes : undefined,
    service: { kind: service.kind, name: service.name },
  }
  const refuse = (refusal: Problem) => setBar({ phase: "editing", refusal, submitted: ask.changes })
  const hooks: PlanHooks = {
    onConfirmed: () => setBar({ phase: "applying" }),
    onFailed: () => setBar(editing),
    inline: {
      here: () => mounted.current,
      refused: refuse,
      applied: (plan, undo, notify) => {
        const rolls = plan.preview.rollouts.some(
          ({ workload, actions }) =>
            workload.kind === service.kind &&
            workload.name === service.name &&
            actions.includes("roll"),
        )
        setBar(
          rolls
            ? { phase: "replacing", since: Date.now(), undo, notify }
            : { phase: "applied", undo },
        )
      },
    },
  }
  const planner = usePlanner(project, draft.applied, true, hooks)
  const apply = useApplyReviewed(project, planner.reopen, { onApplied: draft.applied, hooks })
  const submit = async () => {
    if (bar.phase !== "editing" || !draft.count || draft.blocked !== undefined) return
    setBar({ phase: "planning" })
    let plan: Schemas.PlanResponse
    try {
      plan = await planProject(project, { changes: ask.changes })
    } catch (error) {
      if (mounted.current) refuse(toProblem(error))
      else toastRefusal(t, locale)(error)
      return
    }
    const summary = describe(t, ask, plan, () => service.replicas ?? undefined)
    if (needsDraftReview(plan, summary, bar.refusal ? undefined : effect?.expected, ask.skipped)) {
      setBar(editing)
      planner.reopen(ask, undefined, plan)
    } else apply(ask, plan)
  }
  const pending = draft.count > 0 || draft.blocked !== undefined
  if (bar.phase === "editing" && bar.submitted) {
    const before = bar.submitted
    if (before.length !== ask.changes.length || before.some((c, i) => c !== ask.changes[i]))
      setBar(editing)
  }
  if (pending && (bar.phase === "applied" || "since" in bar)) setBar(editing)

  const following = bar.phase === "replacing" || bar.phase === "failed"
  const { rollout, dataUpdatedAt, error } = useRollout(project, service, following)
  // The cache can still describe the previous release.
  const current = following && dataUpdatedAt >= bar.since ? rollout : undefined
  if (current && following && !pending) {
    if (current.status === "done") setBar({ phase: "applied", undo: bar.undo })
    if (current.status === "stuck" && (bar.phase !== "failed" || current !== bar.rollout))
      setBar({ phase: "failed", since: bar.since, undo: bar.undo, rollout: current })
  }
  const refusal = bar.phase === "editing" ? bar.refusal : undefined
  const failure = refusal && failureOf(t, locale, refusal)
  return {
    bar,
    pending,
    effect: effect?.text,
    current,
    error,
    failure,
    submit,
    details: () => planner.plan(ask),
    dialog: planner.dialog,
    close: () => setBar(editing),
  }
}

export function PendingChanges(props: Props) {
  const state = useDraftApply(props)
  const { bar, pending, dialog, close } = state
  const visible = pending || bar.phase !== "editing"
  const presence = usePresence<HTMLDivElement>(visible)
  const root = presence.props.ref
  useLayoutEffect(() => {
    const node = root.current
    if (!visible && node?.contains(document.activeElement))
      node
        .closest("main")
        ?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')
        ?.focus()
    if (node) node.inert = !visible
  }, [visible, root])
  const dismiss = useEffectEvent(() => close())
  useEffect(() => {
    if (bar.phase !== "applied") return
    const timer = setTimeout(dismiss, 10_000)
    return () => clearTimeout(timer)
  }, [bar.phase])
  return (
    <>
      {presence.mounted ? (
        <div {...presence.props} className="service-draft sticky bottom-3 z-10 mt-6 overlay-motion">
          <BarView {...props} state={state} visible={visible} />
        </div>
      ) : null}
      {dialog}
    </>
  )
}

const primary = {
  editing: "plan.apply",
  planning: "plan.planning",
  applying: "plan.applying",
  replacing: "draft.progress",
  applied: "common.close",
  failed: "common.close",
} as const

type View = Props & { state: ReturnType<typeof useDraftApply>; visible: boolean }

// Keep the last words and actions during the exit.
const BarView = memo(
  function BarView({ project, service, draft, onTab, state }: View) {
    const t = useT()
    const write = useSentence()
    const logs = useLogsReadable(project)
    const action = useRef<HTMLButtonElement>(null)
    const { bar, effect, current, error, failure, submit, details, close } = state
    const { label, edits } = describeDraft(t, draft, service)
    const busy = bar.phase === "planning" || bar.phase === "applying"
    const failed = bar.phase === "failed" || !!failure
    const edit = bar.phase === "editing" || busy
    const undo = "undo" in bar && bar.undo
    const title = () => {
      switch (bar.phase) {
        case "applied":
          return t("toast.applied")
        case "failed":
          return write(bar.rollout.message)
        case "replacing":
          return current ? <Progress service={service} rollout={current} /> : t("draft.replacing")
        default:
          return failure?.title ?? label ?? <DraftEdits edits={edits} />
      }
    }
    const detail = () => {
      if (bar.phase === "failed")
        return bar.rollout.old > 0 ? t("rollout.older", bar.rollout.old) : undefined
      if (bar.phase === "applied") return undefined
      if (bar.phase === "replacing") return error ? t("draft.unread") : t("draft.leaveSafe")
      if (failure)
        return <span className="whitespace-normal wrap-anywhere">{failure.description}</span>
      return (
        <>
          <DraftEdits edits={label ? edits : []} />
          {effect ? <span className="block whitespace-normal">{effect}</span> : null}
        </>
      )
    }
    return (
      <DraftBar
        data-phase={failed ? "failed" : bar.phase}
        role={failed ? "alert" : "status"}
        aria-live={failed ? "assertive" : "polite"}
        label={title()}
        detail={detail()}
        blocked={draft.blocked}
        actions={
          <>
            {edit ? (
              <Button
                variant="ghost"
                size="sm"
                disabled={busy || draft.blocked !== undefined}
                tabIndex={busy ? -1 : undefined}
                onClick={details}
                // The dialog returns focus here. Only the main button stays after Apply.
                onFocus={() => {
                  if (busy) action.current?.focus()
                }}
                focusableWhenDisabled={busy}
              >
                {t("refused.details")}
              </Button>
            ) : null}
            {edit ? (
              <Button variant="ghost" size="sm" disabled={busy} onClick={draft.discard}>
                {t("draft.discard")}
              </Button>
            ) : null}
            {bar.phase === "failed" && logs ? (
              <Button variant="outline" size="sm" onClick={() => onTab("logs")}>
                {t("deployments.seeLogs")}
              </Button>
            ) : null}
            {bar.phase === "failed" && !undo ? (
              <Recovery project={project} service={service} rollout={bar.rollout} />
            ) : null}
            {undo ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  close()
                  undo()
                }}
              >
                {t("toast.undo")}
              </Button>
            ) : null}
            <Button
              size="sm"
              variant={edit ? "default" : "outline"}
              ref={action}
              loading={busy}
              focusableWhenDisabled={busy}
              disabled={draft.blocked !== undefined}
              onClick={edit ? submit : bar.phase === "replacing" ? () => onTab("overview") : close}
            >
              {t(primary[bar.phase])}
            </Button>
          </>
        }
      />
    )
  },
  (_, next) => !next.visible,
)

function Recovery({
  project,
  service,
  rollout,
}: Pick<Props, "project" | "service"> & { rollout: Schemas.RolloutProgress }) {
  const back = useGoBack(project, service)
  return <RollBack project={project} service={service} plan={back.plan ?? rollout.rollback} />
}
