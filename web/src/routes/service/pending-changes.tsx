import {
  memo,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useReducer,
  useRef,
  type ReactNode,
} from "react"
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
import { currentRollout, editing, nextBar, type Bar } from "@/model/draft-apply"
import { needsDraftReview } from "@/model/draft-review"
import type { Service } from "@/model/service"
import { useGoBack, useRollout } from "@/routes/service/standing"
import { Progress, RollBack } from "@/routes/service/status-card"

interface Props {
  project: string
  service: Service
  draft: Draft
  onTab: (tab: "overview" | "logs") => void
}

function useApplyBar({ project, service, draft }: Props) {
  const [bar, dispatch] = useReducer(nextBar, editing)
  const pending = draft.count > 0 || draft.blocked !== undefined
  const read = useRollout(project, service, "since" in bar)
  const { rollout, dataUpdatedAt } = read

  useLayoutEffect(() => {
    dispatch({ type: "edited", changes: draft.withHeld(), pending })
  }, [bar, draft, pending])
  useLayoutEffect(() => {
    if (rollout) dispatch({ type: "rolloutRead", rollout, dataUpdatedAt })
  }, [bar, rollout, dataUpdatedAt])
  useEffect(() => {
    if (bar.phase !== "applied") return
    const timer = setTimeout(() => dispatch({ type: "dismissed" }), 10_000)
    return () => clearTimeout(timer)
  }, [bar.phase])

  return { bar, dispatch, pending, current: currentRollout(bar, read), error: read.error }
}

function useDraftApply(props: Props) {
  const { project, service, draft } = props
  const { bar, dispatch, pending, current, error } = useApplyBar(props)
  const t = useT()
  const { locale } = useI18n()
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
  const refuse = (problem: Problem) =>
    dispatch({ type: "refused", problem, submitted: ask.changes })
  const hooks: PlanHooks = {
    onConfirmed: () => dispatch({ type: "confirmed" }),
    onFailed: () => dispatch({ type: "failed" }),
    inline: {
      here: () => mounted.current,
      refused: refuse,
      applied: (plan, undo, notify) =>
        dispatch({
          type: "applied",
          service,
          rollouts: plan.preview.rollouts,
          since: Date.now(),
          undo,
          notify,
        }),
    },
  }
  const planner = usePlanner(project, draft.applied, true, hooks)
  const apply = useApplyReviewed(project, planner.reopen, { onApplied: draft.applied, hooks })
  const submit = async () => {
    if (bar.phase !== "editing" || !draft.count || draft.blocked !== undefined) return
    dispatch({ type: "submitted" })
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
      dispatch({ type: "review" })
      planner.reopen(ask, undefined, plan)
    } else apply(ask, plan)
  }
  return {
    bar,
    pending,
    effect: effect?.text,
    current,
    error,
    submit,
    details: () => planner.plan(ask),
    dialog: planner.dialog,
    close: () => dispatch({ type: "dismissed" }),
  }
}

export function PendingChanges(props: Props) {
  const state = useDraftApply(props)
  const { bar, pending, dialog } = state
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

type View = Props & { state: ReturnType<typeof useDraftApply>; visible: boolean }

function EditActions({ view, busy, focus }: { view: View; busy: boolean; focus: () => void }) {
  const t = useT()
  return (
    <>
      <Button
        variant="ghost"
        size="sm"
        disabled={busy || view.draft.blocked !== undefined}
        tabIndex={busy ? -1 : undefined}
        onClick={view.state.details}
        // The dialog returns focus here. Only the main button stays after Apply.
        onFocus={busy ? focus : undefined}
        focusableWhenDisabled={busy}
      >
        {t("refused.details")}
      </Button>
      <Button variant="ghost" size="sm" disabled={busy} onClick={view.draft.discard}>
        {t("draft.discard")}
      </Button>
    </>
  )
}

// Keep the last words and actions during the exit.
const BarView = memo(
  function BarView(view: View) {
    const { project, service, draft, onTab, state } = view
    const { bar, effect, current, error, submit, close } = state
    const t = useT()
    const { locale } = useI18n()
    const write = useSentence()
    const logs = useLogsReadable(project)
    const action = useRef<HTMLButtonElement>(null)

    const status = {
      "data-phase": bar.phase,
      role: "status",
      "aria-live": "polite",
      blocked: draft.blocked,
    } as const
    const alert = {
      ...status,
      role: "alert",
      "aria-live": "assertive",
      "data-phase": "failed",
    } as const

    // All phases render the same button in the same slot.
    function actions(
      before: ReactNode,
      text: string,
      onClick: () => void,
      variant: "outline" | "default" = "outline",
      busy = false,
    ) {
      return (
        <>
          {before}
          <Button
            size="sm"
            variant={variant}
            ref={action}
            loading={busy}
            focusableWhenDisabled={busy}
            disabled={draft.blocked !== undefined}
            onClick={onClick}
          >
            {text}
          </Button>
        </>
      )
    }

    function editActions(text: string, busy: boolean) {
      return actions(
        <EditActions view={view} busy={busy} focus={() => action.current?.focus()} />,
        text,
        submit,
        "default",
        busy,
      )
    }

    function undoAction(undo?: () => void) {
      if (!undo) return null
      return (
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
      )
    }

    function draftContent() {
      const { label, edits } = describeDraft(t, draft, service)
      return {
        label: label ?? <DraftEdits edits={edits} />,
        detail: (
          <>
            <DraftEdits edits={label ? edits : []} />
            {effect ? <span className="block whitespace-normal">{effect}</span> : null}
          </>
        ),
      }
    }

    function editingView(problem?: Problem) {
      const buttons = editActions(t("plan.apply"), false)
      if (!problem) return <DraftBar {...status} {...draftContent()} actions={buttons} />
      const failure = failureOf(t, locale, problem)
      return (
        <DraftBar
          {...alert}
          label={failure.title}
          detail={<span className="whitespace-normal wrap-anywhere">{failure.description}</span>}
          actions={buttons}
        />
      )
    }

    function planningView() {
      return (
        <DraftBar {...status} {...draftContent()} actions={editActions(t("plan.planning"), true)} />
      )
    }

    function applyingView() {
      return (
        <DraftBar {...status} {...draftContent()} actions={editActions(t("plan.applying"), true)} />
      )
    }

    function replacingView(undo?: () => void) {
      return (
        <DraftBar
          {...status}
          label={current ? <Progress service={service} rollout={current} /> : t("draft.replacing")}
          detail={error ? t("draft.unread") : t("draft.leaveSafe")}
          actions={actions(undoAction(undo), t("draft.progress"), () => onTab("overview"))}
        />
      )
    }

    function appliedView(undo?: () => void) {
      return (
        <DraftBar
          {...status}
          label={t("toast.applied")}
          actions={actions(undoAction(undo), t("common.close"), close)}
        />
      )
    }

    function failedView({ rollout, undo }: Extract<Bar, { phase: "failed" }>) {
      const recovery = (
        <>
          {logs ? (
            <Button variant="outline" size="sm" onClick={() => onTab("logs")}>
              {t("deployments.seeLogs")}
            </Button>
          ) : null}
          {undo ? (
            undoAction(undo)
          ) : (
            <Recovery project={project} service={service} rollout={rollout} />
          )}
        </>
      )
      return (
        <DraftBar
          {...alert}
          label={write(rollout.message)}
          detail={rollout.old > 0 ? t("rollout.older", rollout.old) : undefined}
          actions={actions(recovery, t("common.close"), close)}
        />
      )
    }

    switch (bar.phase) {
      case "editing":
        return editingView(bar.refusal?.problem)
      case "planning":
        return planningView()
      case "applying":
        return applyingView()
      case "replacing":
        return replacingView(bar.undo)
      case "applied":
        return appliedView(bar.undo)
      case "failed":
        return failedView(bar)
      default:
        return bar satisfies never
    }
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
