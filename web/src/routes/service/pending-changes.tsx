import {
  memo,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useReducer,
  useRef,
  type ComponentProps,
  type ReactNode,
} from "react"
import XIcon from "~icons/ph/x"
import { Button } from "@zeabur-oss/design-system/components/button"
import { DraftBar } from "@zeabur-oss/design-system/components/draft-bar"
import { usePresence } from "@zeabur-oss/design-system/components/presence"

import { toProblem, type Problem, type Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { planProject } from "@/api/zeabur"
import { useApplyReviewed } from "@/components/plan/apply-reviewed"
import type { Draft } from "@/components/plan/draft"
import { DraftEdits } from "@/components/plan/draft-edits"
import { describeDraft, useDraftEffect } from "@/components/plan/draft-words"
import { failureOf } from "@/components/plan/failure"
import { toastRefusal, usePlanner, type PlanAsk, type PlanHooks } from "@/components/plan/planner"
import { useI18n, useSentence, useT } from "@/i18n"
import { currentRollout, editing, nextBar, type Bar } from "@/model/draft-apply"
import { asksMore } from "@/model/decision"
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
    // The forms of a password, allowed addresses, a redirect and maintenance say it.
    says: ["limitsAccess"],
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
  const apply = useApplyReviewed(project, planner.reopen)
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
    if (asksMore(plan.decision, ask.says)) {
      dispatch({ type: "review" })
      planner.reopen(ask, undefined, plan)
    } else void apply(ask, plan, { onApplied: draft.applied, hooks })
  }
  return {
    bar,
    pending,
    effect,
    current,
    error,
    submit,
    details: () => planner.plan({ ...ask, details: true }),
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

// Keep the last words and actions during the exit.
const BarView = memo(
  function BarView(view: View) {
    const { project, service, draft, onTab, state } = view
    const { bar, effect, current, error, submit, details, close } = state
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

    // All phases render their main button in the same slot, so it keeps the focus.
    function actions(
      main: ComponentProps<typeof Button>,
      { before, after }: { before?: ReactNode; after?: ReactNode } = {},
    ) {
      return (
        <>
          {before}
          <Button size="sm" ref={action} {...main} />
          {after}
        </>
      )
    }

    function editActions(text: string, busy = false) {
      const stuck = draft.blocked !== undefined
      return actions(
        {
          children: text,
          onClick: submit,
          loading: busy,
          focusableWhenDisabled: busy,
          disabled: stuck,
        },
        {
          before: (
            <Button variant="ghost" size="sm" disabled={busy} onClick={draft.discard}>
              {t("draft.discard")}
            </Button>
          ),
        },
      )
    }

    /** Undo where there is one, and the cross. */
    function doneActions(undo?: () => void, recovery?: ReactNode) {
      const cross = {
        variant: "ghost",
        size: "icon-sm",
        "aria-label": t("common.close"),
        onClick: close,
        children: <XIcon aria-hidden="true" />,
      } as const
      return undo
        ? actions(undoButton(undo), { after: <Button {...cross} /> })
        : actions(cross, { before: recovery })
    }

    const undoButton = (undo: () => void) =>
      ({
        variant: "outline",
        onClick: () => {
          close()
          undo()
        },
        children: t("toast.undo"),
      }) as const

    /** A sentence under the label that ends with a way to see more. */
    function sentence(text: string | undefined, link: ReactNode) {
      return (
        <span className="block whitespace-normal wrap-anywhere">
          {text} {link}
        </span>
      )
    }

    function draftContent(busy = false) {
      const { label, edits } = describeDraft(t, draft, service)
      return {
        label: label ?? <DraftEdits edits={edits} />,
        detail: (
          <>
            <DraftEdits edits={label || busy ? edits : []} />
            {sentence(
              effect,
              <Button
                variant="link"
                size="xs"
                disabled={busy}
                focusableWhenDisabled={busy}
                tabIndex={busy ? -1 : undefined}
                // The dialog returns the focus here, and only the main button stays after Apply.
                onFocus={busy ? () => action.current?.focus() : undefined}
                onClick={details}
              >
                {t("refused.details")}
              </Button>,
            )}
          </>
        ),
      }
    }

    function editingView(problem?: Problem) {
      if (!problem)
        return <DraftBar {...status} {...draftContent()} actions={editActions(t("plan.apply"))} />
      const failure = failureOf(t, locale, problem)
      return (
        <DraftBar
          {...alert}
          label={failure.title}
          detail={<span className="whitespace-normal wrap-anywhere">{failure.description}</span>}
          actions={editActions(t("common.retry"))}
        />
      )
    }

    function busyView(label: string) {
      return (
        <DraftBar
          {...status}
          detail={draftContent(true).detail}
          label={label}
          actions={editActions(t("plan.apply"), true)}
        />
      )
    }

    function replacingView(undo?: () => void) {
      return (
        <DraftBar
          {...status}
          label={current ? <Progress service={service} rollout={current} /> : t("draft.replacing")}
          detail={sentence(
            t(error ? "draft.unread" : "draft.leaveSafe"),
            <Button
              variant="link"
              size="xs"
              // Without Undo the button that had the focus is gone.
              ref={(node) => {
                if (!undo && document.activeElement === document.body) node?.focus()
              }}
              onClick={() => onTab("overview")}
            >
              {t("draft.progress")}
            </Button>,
          )}
          actions={undo ? actions(undoButton(undo)) : null}
        />
      )
    }

    function appliedView(undo?: () => void) {
      return <DraftBar {...status} label={t("toast.applied")} actions={doneActions(undo)} />
    }

    function failedView({ rollout, undo }: Extract<Bar, { phase: "failed" }>) {
      return (
        <DraftBar
          {...alert}
          label={write(rollout.message)}
          detail={sentence(
            rollout.old > 0 ? t("rollout.older", rollout.old) : undefined,
            logs ? (
              <Button variant="link" size="xs" onClick={() => onTab("logs")}>
                {t("deployments.seeLogs")}
              </Button>
            ) : null,
          )}
          actions={doneActions(
            undo,
            <Recovery project={project} service={service} rollout={rollout} />,
          )}
        />
      )
    }

    switch (bar.phase) {
      case "editing":
        return editingView(bar.refusal?.problem)
      case "planning":
        return busyView(t("plan.planning"))
      case "applying":
        return busyView(t("plan.applying"))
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
