// A build run as its four phases: one progress bar, then a timeline whose phases open into a log.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useEffect, useRef, useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import CheckCircleIcon from "~icons/ph/check-circle"
import CircleDashedIcon from "~icons/ph/circle-dashed"
import MinusCircleIcon from "~icons/ph/minus-circle"
import XCircleIcon from "~icons/ph/x-circle"

import { isUnread } from "@/api/client"
import { buildPhasesQuery } from "@/api/queries/deployments"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import {
  focusPhase,
  foldCached,
  phaseWeights,
  planStop,
  runFinished,
  shortSha,
  stepKind,
  type Build,
  type BuildPhase,
  type BuildRun,
  type BuildStep,
  type PhaseState,
} from "@/model/builds"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { LoadingDots } from "@zeabur-oss/design-system/components/spinner"

const stateWords = {
  succeeded: "builds.state.succeeded",
  failed: "builds.state.failed",
  skipped: "builds.state.skipped",
} as const

function PhaseIcon({ state, className }: { state: PhaseState; className?: string }) {
  const t = useT()
  const size = cn("size-4 shrink-0", className)
  if (state === "running")
    return (
      <span className="flex shrink-0 text-progress">
        <LoadingDots />
      </span>
    )
  if (state === "waiting")
    return <CircleDashedIcon aria-hidden="true" className={cn(size, "text-tertiary")} />
  return (
    <>
      {state === "succeeded" ? (
        <CheckCircleIcon aria-hidden="true" className={cn(size, "text-ok")} />
      ) : state === "failed" ? (
        <XCircleIcon aria-hidden="true" className={cn(size, "text-fail")} />
      ) : (
        <MinusCircleIcon aria-hidden="true" className={cn(size, "text-tertiary")} />
      )}
      <span className="sr-only">{t(stateWords[state])}</span>
    </>
  )
}

const took = (t: Translate, seconds: number | null | undefined) =>
  seconds === null || seconds === undefined ? "" : t("builds.stepTook", seconds)

/** A step's title in plain words, and `BuildKit`'s own words for it. */
function stepTitle(t: Translate, name: string): { title: string; detail?: string } {
  const kind = stepKind(name)
  if (kind.kind === "run") return { title: kind.command }
  if (kind.kind === "other") return { title: kind.name }
  return {
    title: t(`builds.stepName.${kind.kind}`),
    detail: "detail" in kind ? kind.detail : undefined,
  }
}

function stepFact(t: Translate, step: BuildStep, finished: boolean) {
  if (step.cached) return t("builds.stepCached")
  if (step.seconds !== null && step.seconds !== undefined) return took(t, step.seconds)
  if (step.state === "running") return t(finished ? "builds.stepStopped" : "builds.stepRunning")
  return ""
}

function stepState(step: BuildStep, finished: boolean): PhaseState {
  if (step.state === "failed") return "failed"
  if (step.state === "succeeded") return "succeeded"
  if (step.state === "running" && !finished) return "running"
  return "waiting"
}

type Summary = (t: Translate, phase: BuildPhase, run: BuildRun, build: Build) => string

const fetchSummary: Summary = (t, _phase, run, build) => {
  const sha = shortSha(run.revision) ?? ""
  const branch = run.gitRef?.replace(/^refs\/(heads|tags)\//, "")
  if (build.archive) return t("builds.summary.archive")
  return branch ? t("builds.summary.branch", branch, sha) : t("builds.summary.commit", sha)
}

function stoppedSummary(plan: BuildRun["plan"]) {
  if (plan?.keyRefused) return "builds.summary.keyRefused"
  if (plan?.modelUnknown) return "builds.summary.modelUnknown"
  const stop = planStop(plan)
  return stop ? (`builds.summary.stopped.${stop}` as const) : undefined
}

const planSummary: Summary = (t, phase, run) => {
  const stopped = stoppedSummary(run.plan)
  if (stopped) return t(stopped)
  const language = [run.plan?.language, run.plan?.version].filter(Boolean).join(" ")
  if (language) return t("builds.summary.language", language)
  return phase.state === "waiting" ? t("builds.summary.planWaits") : ""
}

const buildSummary: Summary = (t, phase, run) => {
  const failed = phase.steps.find((s) => s.state === "failed")
  const running = phase.steps.findLast((s) => s.state === "running")
  const stats = run.cacheStats
  if (phase.state === "failed" && failed)
    return t("builds.summary.stepFailed", stepTitle(t, failed.name).title)
  if (phase.state === "running" && running)
    return t("builds.summary.stepRunning", stepTitle(t, running.name).title)
  if (phase.state === "waiting")
    return t(runFinished(run) ? "builds.summary.notReached" : "builds.summary.buildWaits")
  return phase.state === "succeeded" && stats
    ? t("builds.summary.steps", stats.total, stats.cached)
    : ""
}

const pushSummary: Summary = (t, phase, run) => {
  if (phase.state === "succeeded") return t("builds.summary.pushed")
  if (phase.state !== "waiting") return ""
  return t(runFinished(run) ? "builds.summary.notPushed" : "builds.summary.pushWaits")
}

const summaries = { fetch: fetchSummary, plan: planSummary, build: buildSummary, push: pushSummary }

/** What a phase's row says beside its title. */
const phaseSummary: Summary = (t, phase, run, build) => {
  if (phase.state !== "skipped") return summaries[phase.name](t, phase, run, build)
  const noPlan = phase.name === "plan" && run.phase !== "Cancelled"
  return t(noPlan ? "builds.summary.noPlan" : "builds.summary.skipped")
}

/** The line under the progress bar: the failed or running phase, else how the run ended. */
function headline(t: Translate, focus: BuildPhase | undefined, run: BuildRun): string {
  if (focus?.state === "failed") return t(`builds.phaseFailed.${focus.name}`)
  if (focus) return t(`builds.phaseRunning.${focus.name}`)
  if (run.phase === "Cancelled") return t("builds.word.cancelled")
  return t(run.phase === "Succeeded" ? "builds.phasesAllDone" : "builds.phasesNotStarted")
}

const barTone = {
  succeeded: "bg-ok",
  running: "bg-progress animate-pulse",
  failed: "bg-fail",
  waiting: "bg-muted",
  skipped: "bg-muted-foreground",
} as const

function Progress({ phases, run }: { phases: BuildPhase[]; run: BuildRun }) {
  const t = useT()
  const total = phases.reduce((sum, p) => sum + (p.seconds ?? 0), 0)
  const weights = phaseWeights(phases)
  const focus = focusPhase(phases)
  const done = phases.filter((p) => p.state === "succeeded").length
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex h-1 min-w-0 gap-0.5 overflow-hidden rounded-full">
        {phases.map((p, i) => (
          <span
            key={p.name}
            title={`${t(`builds.phase.${p.name}`)} ${took(t, p.seconds)}`.trim()}
            className={cn(
              "h-full basis-0 grow-(--grow) first:rounded-l-full last:rounded-r-full",
              barTone[p.state],
            )}
            style={{ "--grow": weights[i] }}
          />
        ))}
      </div>
      <div className="flex min-w-0 items-baseline gap-3 text-sm">
        <span
          className={cn(
            "min-w-0 truncate",
            focus?.state === "failed" ? "text-fail-strong" : "text-main",
          )}
        >
          {headline(t, focus, run)}
        </span>
        <span className="text-secondary tabular-nums">
          {t("builds.phasesDone", done, phases.length)}
        </span>
        {total > 0 ? (
          <span className="ml-auto shrink-0 text-secondary tabular-nums">
            {t("builds.phasesTook", took(t, total))}
          </span>
        ) : null}
      </div>
    </div>
  )
}

type Row =
  | { kind: "step"; step: BuildStep }
  | { kind: "cached"; steps: BuildStep[] }
  | { kind: "line"; text: string; failed?: boolean }
  | { kind: "error"; text: string }
  | { kind: "note"; text: string; running?: boolean }

function stepRows(t: Translate, step: BuildStep, finished: boolean): Row[] {
  const failed = step.state === "failed"
  const rows: Row[] = [{ kind: "step", step }]
  if (step.omittedLines > 0)
    rows.push({ kind: "note", text: t("builds.earlierLines", step.omittedLines) })
  for (const text of step.lines) rows.push({ kind: "line", text, failed })
  if (step.message) rows.push({ kind: "error", text: step.message })
  if (step.state === "running" && !finished)
    rows.push({ kind: "note", text: t("builds.stepRunning"), running: true })
  return rows
}

function rowsOf(t: Translate, phase: BuildPhase, finished: boolean): Row[] {
  const rows: Row[] = []
  if (phase.omittedLines > 0)
    rows.push({ kind: "note", text: t("builds.earlierLines", phase.omittedLines) })
  for (const text of phase.lines) rows.push({ kind: "line", text })
  if (phase.message) rows.push({ kind: "error", text: phase.message })
  if (phase.omittedSteps > 0)
    rows.push({ kind: "note", text: t("builds.earlierSteps", phase.omittedSteps) })
  for (const entry of foldCached(phase.steps))
    rows.push(
      ...("cached" in entry
        ? [{ kind: "cached", steps: entry.cached } as const]
        : stepRows(t, entry.step, finished)),
    )
  return rows
}

function StepTitle({ step, finished }: { step: BuildStep; finished: boolean }) {
  const t = useT()
  const label = stepTitle(t, step.name)
  const failed = step.state === "failed"
  return (
    <div
      className={cn(
        "flex min-w-0 items-center gap-2 border-t border-main px-4 pt-2 pb-1 first:border-t-0",
        failed && "bg-fail-soft/40",
      )}
    >
      <PhaseIcon state={stepState(step, finished)} className="size-3.5" />
      <span
        className={cn("min-w-0 text-sm wrap-anywhere", failed ? "text-fail-strong" : "text-main")}
        title={step.name}
      >
        {label.title}
      </span>
      {label.detail ? (
        <span
          className="hidden min-w-0 flex-1 truncate font-mono text-tertiary sm:block"
          title={label.detail}
          translate="no"
        >
          {label.detail}
        </span>
      ) : null}
      <span className="ml-auto shrink-0 text-secondary tabular-nums">
        {stepFact(t, step, finished)}
      </span>
    </div>
  )
}

function RowView({ row, finished }: { row: Row; finished: boolean }) {
  const t = useT()
  switch (row.kind) {
    case "step":
      return <StepTitle step={row.step} finished={finished} />
    case "cached":
      return (
        <div className="flex min-w-0 items-center gap-2 px-4 py-1.5 text-tertiary last:pb-2">
          <MinusCircleIcon aria-hidden="true" className="size-3.5 shrink-0" />
          <span className="truncate">
            {t(
              "builds.cachedSteps",
              row.steps.length,
              t(
                "common.list",
                row.steps.map((s) => stepTitle(t, s.name).title),
              ),
            )}
          </span>
        </div>
      )
    case "error":
      return (
        <div
          data-error
          className="bg-fail-soft px-4 pt-1 pb-2 font-mono break-words whitespace-pre-wrap text-fail-strong"
          lang="en"
          translate="no"
        >
          {row.text}
        </div>
      )
    case "note":
      return (
        <div className="flex items-center gap-1 px-4 text-tertiary last:pb-1.5">
          {row.running ? <LoadingDots /> : null}
          {row.text}
        </div>
      )
    case "line":
      return (
        <div
          className={cn(
            "px-4 font-mono break-words whitespace-pre-wrap text-main last:pb-1.5",
            row.failed && "bg-fail-soft/40",
          )}
          translate="no"
        >
          {row.text || " "}
        </div>
      )
  }
}

/** A phase's output as one box: its lines, then each step with its own lines. It scrolls to the
 * error, or to the end while the run goes on. */
function PhaseLog({ phase, finished }: { phase: BuildPhase; finished: boolean }) {
  const t = useT()
  const frame = useRef<HTMLDivElement>(null)
  const following = useRef(true)
  const rows = rowsOf(t, phase, finished)
  useEffect(() => {
    const el = frame.current
    if (!el || !following.current) return
    const error = el.querySelector<HTMLElement>("[data-error]")
    if (error) el.scrollTop = error.offsetTop - el.clientHeight / 2
    else if (!finished) el.scrollTop = el.scrollHeight
  }, [phase, finished])
  if (rows.length === 0) return <p className="text-sm text-secondary">{t("builds.noOutput")}</p>
  return (
    <div
      onScroll={({ currentTarget: el }) => {
        following.current = el.scrollHeight - el.clientHeight - el.scrollTop < 2
      }}
      ref={frame}
      className="max-h-120 min-w-0 overflow-auto rounded-xl border border-main bg-card text-xs leading-5"
    >
      {rows.map((row, i) => (
        // Rows only grow at the end while a run goes on.
        <RowView key={i} row={row} finished={finished} />
      ))}
    </div>
  )
}

const Caret = ({ open }: { open: boolean }) =>
  open ? (
    <CaretDownIcon aria-hidden="true" className="size-3" />
  ) : (
    <CaretRightIcon aria-hidden="true" className="size-3" />
  )

const opensItself = (state: PhaseState) => state === "failed" || state === "running"

/** Open while `state` fails or runs, and opened again when it turns to either; a click toggles. */
function useOpenOn(state: PhaseState) {
  const [open, setOpen] = useState(opensItself(state))
  const [seen, setSeen] = useState(state)
  if (seen !== state) {
    setSeen(state)
    if (opensItself(state)) setOpen(true)
  }
  return [open, setOpen] as const
}

function PhaseHeader({
  phase,
  summary,
  open,
  onToggle,
}: {
  phase: BuildPhase
  summary: string
  open: boolean | undefined
  onToggle: () => void
}) {
  const t = useT()
  const dim = phase.state === "waiting" || phase.state === "skipped"
  return (
    <button
      type="button"
      disabled={open === undefined}
      aria-expanded={open}
      onClick={onToggle}
      className="flex min-w-0 items-baseline gap-3 text-left disabled:cursor-default"
    >
      <span className={cn("shrink-0 text-sm font-medium", dim ? "text-secondary" : "text-main")}>
        {t(`builds.phase.${phase.name}`)}
      </span>
      <span
        className={cn(
          "min-w-0 truncate text-sm",
          phase.state === "failed" ? "text-fail-strong" : "text-secondary",
        )}
      >
        {summary}
      </span>
      <span className="ml-auto flex shrink-0 items-center gap-1 text-xs text-secondary tabular-nums">
        {took(t, phase.seconds)}
        {open === undefined ? null : <Caret open={open} />}
      </span>
    </button>
  )
}

function PhaseRow({
  phase,
  run,
  build,
  finished,
  last,
}: {
  phase: BuildPhase
  run: BuildRun
  build: Build
  finished: boolean
  last: boolean
}) {
  const t = useT()
  const has = phase.steps.length > 0 || phase.lines.length > 0 || Boolean(phase.message)
  const [open, setOpen] = useOpenOn(phase.state)
  return (
    <li className="relative flex min-w-0 gap-3 pb-4 last:pb-0">
      {last ? null : (
        <span aria-hidden="true" className="absolute top-6 bottom-1 left-2 border-l border-main" />
      )}
      <span className="mt-0.5 flex w-4 shrink-0 justify-center">
        <PhaseIcon state={phase.state} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <PhaseHeader
          phase={phase}
          summary={phaseSummary(t, phase, run, build)}
          open={has ? open : undefined}
          onToggle={() => setOpen(!open)}
        />
        {open && has ? <PhaseLog phase={phase} finished={finished} /> : null}
      </div>
    </li>
  )
}

function PhaseList({
  detail,
  run,
  build,
  finished,
}: {
  detail: UseQueryResult<{ phases: BuildPhase[] }>
  run: BuildRun
  build: Build
  finished: boolean
}) {
  if (detail.isPending) return <Skeleton variant="card" className="h-24 w-full" />
  if (isUnread(detail)) return <Problem error={detail.error} />
  const { phases } = detail.data
  return (
    <ol className="flex min-w-0 flex-col">
      {phases.map((p, i) => (
        <PhaseRow
          key={p.name}
          phase={p}
          run={run}
          build={build}
          finished={finished}
          last={i === phases.length - 1}
        />
      ))}
    </ol>
  )
}

/** A run's progress bar, and its phases behind a toggle, open at first for the newest run while it
 * builds or when it failed. `rawLog` follows the phases. */
export function RunPhases({
  project,
  run,
  build,
  newest,
  children,
}: {
  project: string
  run: BuildRun
  build: Build
  newest: boolean
  /** Under the steps, once open. */
  children?: ReactNode
}) {
  const t = useT()
  const finished = runFinished(run)
  const [open, setOpen] = useState(newest && (!finished || run.phase === "Failed"))
  const detail = useQuery({
    ...buildPhasesQuery(project, run.name, run.phase, finished),
    enabled: open,
  })
  // Closed details stop polling, so the list's summary is the newer one then.
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-3">
      {open || run.phase !== "Succeeded" ? (
        <Progress phases={open ? (detail.data?.phases ?? run.phases) : run.phases} run={run} />
      ) : null}
      <Button
        variant="ghost"
        size="xs"
        className="-mt-1 -ml-2 self-start"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {t(open ? "builds.hidePhases" : "builds.showPhases")}
        {run.revision ? <span className="sr-only"> {shortSha(run.revision)}</span> : null}
        <Caret open={open} />
      </Button>
      {open ? (
        <>
          <PhaseList detail={detail} run={run} build={build} finished={finished} />
          {children}
        </>
      ) : null}
    </div>
  )
}
