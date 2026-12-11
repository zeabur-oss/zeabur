// PROTOTYPE (proto/build-log): three ways to show one build record in the Builds tab, picked by
// `?variant=`. Throwaway; zh-TW strings only.
import { useQuery } from "@tanstack/react-query"
import { useEffect, useRef, useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import CheckCircleIcon from "~icons/ph/check-circle"
import CircleDashedIcon from "~icons/ph/circle-dashed"
import MinusCircleIcon from "~icons/ph/minus-circle"
import XCircleIcon from "~icons/ph/x-circle"

import { buildStepsQuery } from "@/api/queries"
import { Problem } from "@/components/problem"
import { cn } from "@/lib/utils"
import { runFinished, type Build, type BuildRun, type BuildStep } from "@/model/builds"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Meter } from "@zeabur-oss/design-system/components/meter"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { LoadingDots } from "@zeabur-oss/design-system/components/spinner"
import {
  focusOf,
  foldCached,
  phasesOf,
  seconds,
  stepLabel,
  type Phase,
  type PhaseKey,
  type PhaseState,
} from "./phases"

export const variants = [
  { key: "A", name: "階段時間軸" },
  { key: "B", name: "階段摘要和耗時" },
  { key: "C", name: "日誌為主" },
  { key: "D", name: "A 加大進度條和 C 的日誌" },
] as const
export type VariantKey = (typeof variants)[number]["key"]

interface RecordProps {
  project: string
  run: BuildRun
  build: Build
  newest: boolean
  rawLog: ReactNode
}

function usePhases(project: string, run: BuildRun, build: Build) {
  const finished = runFinished(run)
  const steps = useQuery({
    ...buildStepsQuery(project, run.name, run.phase),
    refetchInterval: finished ? false : 3_000,
  })
  return { steps, phases: phasesOf(run, build, steps.data), finished }
}

function PhaseIcon({ state, className }: { state: PhaseState; className?: string }) {
  const size = cn("size-4 shrink-0", className)
  if (state === "running") return <LoadingDots className={cn("text-progress", className)} />
  if (state === "done")
    return <CheckCircleIcon aria-hidden="true" className={cn(size, "text-ok")} />
  if (state === "failed")
    return <XCircleIcon aria-hidden="true" className={cn(size, "text-fail")} />
  if (state === "skipped")
    return <MinusCircleIcon aria-hidden="true" className={cn(size, "text-tertiary")} />
  return <CircleDashedIcon aria-hidden="true" className={cn(size, "text-tertiary")} />
}

function stepFact(step: BuildStep, finished: boolean) {
  if (step.cached) return "沿用上次結果"
  if (step.seconds !== null && step.seconds !== undefined) return seconds(step.seconds)
  if (step.state === "running") return finished ? "已中止" : "進行中"
  return ""
}

/** A step's or phase's last output lines; all of them one press away. */
function Output({
  lines,
  omitted,
  last = 8,
}: {
  lines: string[]
  omitted?: number
  last?: number
}) {
  const [all, setAll] = useState(false)
  if (lines.length === 0) return null
  const hidden = all ? 0 : Math.max(0, lines.length - last)
  return (
    <div className="flex min-w-0 flex-col items-start gap-1">
      {hidden > 0 || (omitted ?? 0) > 0 ? (
        <Button variant="ghost" size="xs" className="-ml-2" onClick={() => setAll(!all)}>
          {all ? "只看最後幾行" : `顯示前面 ${hidden + (omitted ?? 0)} 行`}
        </Button>
      ) : null}
      <pre
        className="max-h-96 w-full overflow-auto rounded-lg bg-muted px-3 py-2 font-mono text-xs leading-5 text-main"
        translate="no"
      >
        {lines.slice(hidden).join("\n")}
      </pre>
    </div>
  )
}

function Loading({ error }: { error: unknown }) {
  return error ? <Problem error={error} /> : <Skeleton variant="card" className="h-24 w-full" />
}

/* ------------------------------------------------------------------------------------------- */
/* A: the phases as a timeline, each step nested under its phase.                              */

function StepRowA({ step, finished }: { step: BuildStep; finished: boolean }) {
  const label = stepLabel(step.name)
  const failed = step.state === "failed"
  const [open, setOpen] = useState(failed)
  const more = step.lines.length > 0 || !!step.message
  const fact = stepFact(step, finished)
  return (
    <li className="flex min-w-0 flex-col gap-2 py-1.5">
      <button
        type="button"
        disabled={!more}
        onClick={() => setOpen(!open)}
        className="flex min-w-0 items-baseline gap-2 text-left text-sm disabled:cursor-default"
      >
        <span className={cn("min-w-0 truncate", failed ? "text-fail-strong" : "text-main")}>
          {label.title}
        </span>
        {label.detail ? (
          <span
            className="hidden min-w-0 truncate font-mono text-xs text-tertiary sm:inline"
            translate="no"
          >
            {label.detail}
          </span>
        ) : null}
        <span className="ml-auto flex shrink-0 items-center gap-1 text-xs text-secondary tabular-nums">
          {step.state === "running" && !finished ? <LoadingDots /> : null}
          {fact}
          {more ? (
            open ? (
              <CaretDownIcon aria-hidden="true" className="size-3" />
            ) : (
              <CaretRightIcon aria-hidden="true" className="size-3" />
            )
          ) : null}
        </span>
      </button>
      {open ? (
        <div className="flex min-w-0 flex-col gap-2">
          {step.message ? (
            <p className="text-sm break-words text-fail-strong" lang="en" translate="no">
              {step.message}
            </p>
          ) : null}
          <Output lines={step.lines} omitted={step.omittedLines} />
        </div>
      ) : null}
    </li>
  )
}

function CachedRowA({ steps }: { steps: BuildStep[] }) {
  const [open, setOpen] = useState(false)
  return (
    <li className="flex min-w-0 flex-col py-1.5">
      <button
        type="button"
        onClick={() => setOpen(!open)}
        className="flex items-center gap-2 text-left text-sm text-secondary"
      >
        {steps.length} 個步驟沿用上次的結果
        {open ? (
          <CaretDownIcon aria-hidden="true" className="size-3" />
        ) : (
          <CaretRightIcon aria-hidden="true" className="size-3" />
        )}
      </button>
      {open ? (
        <ul className="mt-1 flex flex-col">
          {steps.map((s, i) => (
            <li key={i} className="flex min-w-0 items-baseline gap-2 py-1 text-sm text-secondary">
              <span className="truncate">{stepLabel(s.name).title}</span>
              <span className="truncate font-mono text-xs text-tertiary" translate="no">
                {stepLabel(s.name).detail}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </li>
  )
}

function PhaseRowA({ phase, finished, last }: { phase: Phase; finished: boolean; last: boolean }) {
  const has = phase.steps.length > 0 || phase.lines.length > 0 || !!phase.error
  const [open, setOpen] = useState(phase.state === "failed" || phase.state === "running")
  return (
    <li className="relative flex min-w-0 gap-3 pb-4 last:pb-0">
      {last ? null : (
        <span aria-hidden="true" className="absolute top-6 bottom-1 left-2 border-l border-main" />
      )}
      <span className="mt-0.5 flex w-4 shrink-0 justify-center">
        <PhaseIcon state={phase.state} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <button
          type="button"
          disabled={!has}
          onClick={() => setOpen(!open)}
          className="flex min-w-0 flex-col gap-0.5 text-left disabled:cursor-default"
        >
          <span className="flex min-w-0 items-baseline gap-3">
            <span
              className={cn(
                "shrink-0 text-sm font-medium",
                phase.state === "waiting" || phase.state === "skipped"
                  ? "text-secondary"
                  : "text-main",
              )}
            >
              {phase.title}
            </span>
            <span
              className={cn(
                "hidden min-w-0 truncate text-sm sm:inline",
                phase.state === "failed" ? "text-fail-strong" : "text-secondary",
              )}
            >
              {phase.summary}
            </span>
            <span className="ml-auto flex shrink-0 items-center gap-1 text-xs text-secondary tabular-nums">
              {seconds(phase.seconds)}
              {has ? (
                open ? (
                  <CaretDownIcon aria-hidden="true" className="size-3" />
                ) : (
                  <CaretRightIcon aria-hidden="true" className="size-3" />
                )
              ) : null}
            </span>
          </span>
          <span
            className={cn(
              "text-sm sm:hidden",
              phase.state === "failed" ? "text-fail-strong" : "text-secondary",
            )}
          >
            {phase.summary}
          </span>
        </button>
        {open && has ? (
          <div className="flex min-w-0 flex-col gap-2 pt-1">
            {phase.error ? (
              <p className="text-sm break-words text-fail-strong" lang="en" translate="no">
                {phase.error}
              </p>
            ) : null}
            <Output lines={phase.lines} />
            {phase.steps.length > 0 ? (
              <ul className="flex min-w-0 flex-col">
                {foldCached(phase.steps).map((entry, i) =>
                  "cached" in entry && Array.isArray(entry.cached) ? (
                    <CachedRowA key={i} steps={entry.cached} />
                  ) : (
                    <StepRowA key={i} step={entry as BuildStep} finished={finished} />
                  ),
                )}
              </ul>
            ) : null}
          </div>
        ) : null}
      </div>
    </li>
  )
}

export function VariantA({ project, run, build, newest, rawLog }: RecordProps) {
  const { steps, phases, finished } = usePhases(project, run, build)
  const [open, setOpen] = useState(newest && (!finished || run.phase === "Failed"))
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <Button variant="ghost" size="xs" className="-ml-2 self-start" onClick={() => setOpen(!open)}>
        {open ? "收起過程" : "建置過程"}
      </Button>
      {open ? (
        steps.isPending || steps.isError ? (
          <Loading error={steps.error} />
        ) : (
          <>
            <ol className="flex min-w-0 flex-col">
              {phases.map((p, i) => (
                <PhaseRowA
                  key={p.key}
                  phase={p}
                  finished={finished}
                  last={i === phases.length - 1}
                />
              ))}
            </ol>
            {rawLog}
          </>
        )
      ) : null}
    </div>
  )
}

/* ------------------------------------------------------------------------------------------- */
/* B: four phases side by side, one picked below with where its time went.                      */

const meterTone = {
  done: "ok",
  running: "ok",
  failed: "over",
  waiting: "muted",
  skipped: "muted",
} as const

function PhaseStripB({
  phases,
  current,
  onPick,
}: {
  phases: Phase[]
  current: PhaseKey | undefined
  onPick: (key: PhaseKey) => void
}) {
  return (
    <div className="-mx-2 grid grid-cols-2 gap-x-2 gap-y-2 sm:grid-cols-4">
      {phases.map((p) => (
        <button
          key={p.key}
          type="button"
          onClick={() => onPick(p.key)}
          aria-pressed={current === p.key}
          className={cn(
            "flex min-w-0 flex-col gap-2 rounded-lg px-2 py-2 text-left hover:bg-muted",
            current === p.key && "bg-muted",
          )}
        >
          <Meter
            value={p.state === "done" || p.state === "failed" ? 1 : p.state === "running" ? 0.5 : 0}
            tone={meterTone[p.state]}
            size="sm"
          />
          <span className="flex min-w-0 items-center gap-1.5">
            <PhaseIcon state={p.state} />
            <span
              className={cn(
                "truncate text-sm font-medium",
                p.state === "waiting" ? "text-secondary" : "text-main",
              )}
            >
              {p.title}
            </span>
            <span className="ml-auto shrink-0 text-xs text-secondary tabular-nums">
              {seconds(p.seconds)}
            </span>
          </span>
          <span
            className={cn(
              "line-clamp-2 text-xs",
              p.state === "failed" ? "text-fail-strong" : "text-secondary",
            )}
          >
            {p.summary}
          </span>
        </button>
      ))}
    </div>
  )
}

function WaterfallB({ steps, finished }: { steps: BuildStep[]; finished: boolean }) {
  const longest = Math.max(1, ...steps.map((s) => s.seconds ?? 0))
  const [openStep, setOpenStep] = useState<number | undefined>(() => {
    const i = steps.findIndex((s) => s.state === "failed")
    return i >= 0 ? i : undefined
  })
  return (
    <ul className="flex min-w-0 flex-col divide-y divide-main">
      {steps.map((step, i) => {
        const label = stepLabel(step.name)
        const more = step.lines.length > 0 || !!step.message
        const failed = step.state === "failed"
        return (
          <li key={i} className="flex min-w-0 flex-col gap-2 py-2">
            <button
              type="button"
              disabled={!more}
              onClick={() => setOpenStep(openStep === i ? undefined : i)}
              className="grid min-w-0 grid-cols-1 items-center gap-x-4 gap-y-1 text-left text-sm disabled:cursor-default sm:grid-cols-2"
            >
              <span className="flex min-w-0 items-baseline gap-2">
                <span className="w-7 shrink-0 text-xs text-tertiary tabular-nums">
                  {label.count}
                </span>
                <span className={cn("truncate", failed ? "text-fail-strong" : "text-main")}>
                  {label.title}
                </span>
              </span>
              <span className="flex min-w-0 items-center gap-3">
                {step.cached ? (
                  <span className="flex-1 text-xs text-tertiary">沿用上次結果</span>
                ) : (
                  <Meter
                    value={
                      step.seconds === null || step.seconds === undefined
                        ? undefined
                        : step.seconds / longest
                    }
                    tone={failed ? "over" : "ok"}
                    size="sm"
                    className="flex-1"
                  />
                )}
                <span className="flex w-16 shrink-0 items-center justify-end gap-1 text-xs text-secondary tabular-nums">
                  {step.state === "running" && !finished ? <LoadingDots /> : null}
                  {step.cached ? "" : stepFact(step, finished)}
                </span>
              </span>
            </button>
            {openStep === i ? (
              <div className="flex min-w-0 flex-col gap-2">
                {step.message ? (
                  <p className="text-sm break-words text-fail-strong" lang="en" translate="no">
                    {step.message}
                  </p>
                ) : null}
                <Output lines={step.lines} omitted={step.omittedLines} />
              </div>
            ) : null}
          </li>
        )
      })}
    </ul>
  )
}

export function VariantB({ project, run, build, newest, rawLog }: RecordProps) {
  const { steps, phases, finished } = usePhases(project, run, build)
  const focus = focusOf(phases)
  const [picked, setPicked] = useState<PhaseKey | undefined>()
  const [open, setOpen] = useState(newest)
  const current = picked ?? focus?.key ?? (newest ? "build" : undefined)
  const phase = phases.find((p) => p.key === current)
  if (steps.isPending || steps.isError) return <Loading error={steps.error} />
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-3">
      <PhaseStripB
        phases={phases}
        current={open ? current : undefined}
        onPick={(key) => {
          setOpen(!(open && key === current))
          setPicked(key)
        }}
      />
      {open && phase ? (
        <div className="flex min-w-0 flex-col gap-2 border-t border-main pt-3">
          {phase.error ? (
            <p className="text-sm break-words text-fail-strong" lang="en" translate="no">
              {phase.error}
            </p>
          ) : null}
          <Output lines={phase.lines} />
          {phase.steps.length > 0 ? (
            <WaterfallB steps={phase.steps} finished={finished} />
          ) : phase.lines.length === 0 && !phase.error ? (
            <p className="text-sm text-secondary">
              {phase.state === "waiting" ? "還沒開始。" : "這個階段沒有輸出。"}
            </p>
          ) : null}
          {rawLog}
        </div>
      ) : null}
    </div>
  )
}

/* ------------------------------------------------------------------------------------------- */
/* C: one log for the whole build, its phases and steps marked in the gutter.                   */

type LogRow =
  | { kind: "phase"; phase: Phase }
  | { kind: "step"; step: BuildStep; phase: PhaseKey }
  | { kind: "line"; text: string; failed?: boolean }
  | { kind: "error"; text: string }
  | { kind: "note"; text: string }

function logRows(phases: Phase[], finished: boolean): LogRow[] {
  const rows: LogRow[] = []
  for (const phase of phases) {
    if (phase.state === "waiting" && phase.steps.length === 0) continue
    rows.push({ kind: "phase", phase })
    for (const text of phase.lines) rows.push({ kind: "line", text })
    if (phase.error) rows.push({ kind: "error", text: phase.error })
    for (const step of phase.steps) {
      rows.push({ kind: "step", step, phase: phase.key })
      if (step.omittedLines > 0)
        rows.push({ kind: "note", text: `前面還有 ${step.omittedLines} 行` })
      for (const text of step.lines)
        rows.push({ kind: "line", text, failed: step.state === "failed" })
      if (step.message) rows.push({ kind: "error", text: step.message })
      if (step.state === "running" && !finished) rows.push({ kind: "note", text: "進行中" })
    }
  }
  return rows
}

function LogC({ phases, finished }: { phases: Phase[]; finished: boolean }) {
  const frame = useRef<HTMLDivElement>(null)
  const rows = logRows(phases, finished)
  const failed = phases.some((p) => p.state === "failed")
  useEffect(() => {
    const el = frame.current
    if (!el) return
    const target = el.querySelector<HTMLElement>("[data-error]")
    if (target) el.scrollTop = target.offsetTop - el.clientHeight / 2
    else if (!finished) el.scrollTop = el.scrollHeight
  }, [rows.length, finished])
  return (
    <div
      ref={frame}
      className="max-h-160 min-w-0 overflow-auto rounded-xl border border-main bg-card pb-2 text-xs leading-5"
    >
      {rows.map((row, i) => {
        if (row.kind === "phase")
          return (
            <div
              key={i}
              id={`phase-${row.phase.key}`}
              className="sticky top-0 z-10 flex items-center gap-2 border-y border-main bg-card px-4 py-1.5 first:border-t-0"
            >
              <PhaseIcon state={row.phase.state} className="size-3.5" />
              <span className="shrink-0 text-sm font-medium text-main">{row.phase.title}</span>
              <span
                className={cn(
                  "truncate text-xs",
                  row.phase.state === "failed" ? "text-fail-strong" : "text-secondary",
                )}
              >
                {row.phase.summary}
              </span>
              <span className="ml-auto shrink-0 text-xs text-secondary tabular-nums">
                {seconds(row.phase.seconds)}
              </span>
            </div>
          )
        if (row.kind === "step") {
          const label = stepLabel(row.step.name)
          return (
            <div key={i} className="flex min-w-0 gap-3 px-4 pt-2">
              <span
                className="hidden w-40 shrink-0 truncate text-right text-secondary sm:block"
                title={row.step.name}
              >
                {label.title}
              </span>
              <span className="flex min-w-0 flex-1 items-baseline gap-2">
                <span className="truncate font-mono text-tertiary" translate="no">
                  <span className="sm:hidden">{label.title} </span>
                  {label.detail ?? (label.title === row.step.name ? "" : row.step.name)}
                </span>
                <span className="ml-auto shrink-0 text-tertiary tabular-nums">
                  {stepFact(row.step, finished)}
                </span>
              </span>
            </div>
          )
        }
        const gutter = <span className="hidden w-40 shrink-0 sm:block" />
        if (row.kind === "error")
          return (
            <div key={i} data-error className="flex min-w-0 gap-3 bg-fail-soft px-4 py-1">
              {gutter}
              <span
                className="min-w-0 flex-1 font-mono break-words whitespace-pre-wrap text-fail-strong"
                lang="en"
                translate="no"
              >
                {row.text}
              </span>
            </div>
          )
        if (row.kind === "note")
          return (
            <div key={i} className="flex min-w-0 gap-3 px-4">
              {gutter}
              <span className="flex items-center gap-1 text-tertiary">
                {row.text === "進行中" ? <LoadingDots /> : null}
                {row.text}
              </span>
            </div>
          )
        return (
          <div key={i} className={cn("flex min-w-0 gap-3 px-4", row.failed && "bg-fail-soft/40")}>
            {gutter}
            <span className="min-w-0 flex-1 font-mono whitespace-pre-wrap text-main" translate="no">
              {row.text}
            </span>
          </div>
        )
      })}
      {failed || finished ? null : <div className="h-2" />}
    </div>
  )
}

export function VariantC({ project, run, build, newest, rawLog }: RecordProps) {
  const { steps, phases, finished } = usePhases(project, run, build)
  const [open, setOpen] = useState(newest && (!finished || run.phase === "Failed"))
  if (steps.isPending || steps.isError) return <Loading error={steps.error} />
  return (
    <div className="mt-1 flex min-w-0 flex-col gap-2">
      <div className="flex min-w-0 flex-wrap items-center gap-x-1 gap-y-1">
        {phases.map((p) => (
          <Button
            key={p.key}
            variant="ghost"
            size="xs"
            className={cn("first:-ml-2", p.state === "failed" && "text-fail-strong")}
            onClick={() => {
              setOpen(true)
              requestAnimationFrame(() =>
                document.getElementById(`phase-${p.key}`)?.scrollIntoView({ block: "nearest" }),
              )
            }}
          >
            <PhaseIcon state={p.state} className="size-3.5" />
            {p.title}
            {p.seconds !== undefined ? (
              <span className="text-secondary tabular-nums">{seconds(p.seconds)}</span>
            ) : null}
          </Button>
        ))}
        <Button variant="ghost" size="xs" className="ml-auto" onClick={() => setOpen(!open)}>
          {open ? "收起日誌" : "看日誌"}
        </Button>
      </div>
      {open ? (
        <>
          <LogC phases={phases} finished={finished} />
          {rawLog}
        </>
      ) : null}
    </div>
  )
}

/* ------------------------------------------------------------------------------------------- */
/* D: A's borderless timeline under one progress bar for the whole build; a phase opens into     */
/* C's log, its steps marked in the log.                                                         */

const barTone: Record<PhaseState, string> = {
  done: "bg-ok",
  running: "bg-progress animate-pulse",
  failed: "bg-fail",
  waiting: "bg-muted",
  skipped: "bg-muted",
}

function ProgressD({ phases, finished }: { phases: Phase[]; finished: boolean }) {
  const total = phases.reduce((t, p) => t + (p.seconds ?? 0), 0)
  const floor = Math.max(total * 0.06, 1)
  const weight = (p: Phase) =>
    p.state === "waiting" || p.state === "skipped"
      ? Math.max(total * 0.12, 1)
      : Math.max(p.seconds ?? 0, floor)
  const focus = focusOf(phases)
  const doneCount = phases.filter((p) => p.state === "done").length
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex h-1 min-w-0 gap-0.5 overflow-hidden rounded-full">
        {phases.map((p) => (
          <span
            key={p.key}
            title={`${p.title} ${seconds(p.seconds)}`}
            className={cn("h-full first:rounded-l-full last:rounded-r-full", barTone[p.state])}
            style={{ flexGrow: weight(p), flexBasis: 0 }}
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
          {focus
            ? focus.state === "failed"
              ? `${focus.title}失敗`
              : focus.state === "running"
                ? `正在${focus.title}`
                : focus.title
            : finished
              ? "全部完成"
              : "等待開始"}
        </span>
        <span className="text-secondary tabular-nums">
          {doneCount} / {phases.length} 個階段
        </span>
        <span className="ml-auto shrink-0 text-secondary tabular-nums">
          {total > 0 ? `共 ${seconds(total)}` : ""}
        </span>
      </div>
    </div>
  )
}

type RowD =
  | { kind: "step"; step: BuildStep }
  | { kind: "cached"; steps: BuildStep[] }
  | { kind: "line"; text: string; failed?: boolean }
  | { kind: "error"; text: string }
  | { kind: "note"; text: string; running?: boolean }

function rowsD(phase: Phase, finished: boolean): RowD[] {
  const rows: RowD[] = []
  for (const text of phase.lines) rows.push({ kind: "line", text })
  for (const entry of foldCached(phase.steps)) {
    if ("cached" in entry && Array.isArray(entry.cached)) {
      rows.push({ kind: "cached", steps: entry.cached })
      continue
    }
    const step = entry as BuildStep
    rows.push({ kind: "step", step })
    if (step.omittedLines > 0) rows.push({ kind: "note", text: `前面還有 ${step.omittedLines} 行` })
    for (const text of step.lines)
      rows.push({
        kind: "line",
        text,
        failed: step.state === "failed",
      })
    if (step.message) rows.push({ kind: "error", text: step.message })
    if (step.state === "running" && !finished)
      rows.push({ kind: "note", text: "進行中", running: true })
  }
  return rows
}

function PhaseLogD({ phase, finished }: { phase: Phase; finished: boolean }) {
  const frame = useRef<HTMLDivElement>(null)
  const rows = rowsD(phase, finished)
  useEffect(() => {
    const el = frame.current
    if (!el) return
    const target = el.querySelector<HTMLElement>("[data-error]")
    if (target) el.scrollTop = target.offsetTop - el.clientHeight / 2
    else if (!finished) el.scrollTop = el.scrollHeight
  }, [rows.length, finished])
  const error = phase.error ? (
    <p className="text-sm break-words text-fail-strong" lang="en" translate="no">
      {phase.error}
    </p>
  ) : null
  if (rows.length === 0)
    return error ?? <p className="text-sm text-secondary">這個階段沒有輸出。</p>
  return (
    <div className="flex min-w-0 flex-col gap-2">
      {error}
      <div
        ref={frame}
        className="max-h-120 min-w-0 overflow-auto rounded-xl border border-main bg-card text-xs leading-5"
      >
        {rows.map((row, i) => {
          if (row.kind === "step") {
            const label = stepLabel(row.step.name)
            const failed = row.step.state === "failed"
            return (
              <div
                key={i}
                className={cn(
                  "flex min-w-0 items-center gap-2 border-t border-main px-4 pt-2 pb-1 first:border-t-0",
                  failed && "bg-fail-soft",
                )}
              >
                <PhaseIcon
                  state={
                    failed
                      ? "failed"
                      : row.step.state === "running" && !finished
                        ? "running"
                        : row.step.state === "succeeded"
                          ? "done"
                          : "waiting"
                  }
                  className="size-3.5"
                />
                <span className={cn("truncate text-sm", failed ? "text-fail-strong" : "text-main")}>
                  {label.title}
                </span>
                {label.detail ? (
                  <span
                    className="hidden truncate font-mono text-tertiary sm:inline"
                    translate="no"
                  >
                    {label.detail}
                  </span>
                ) : null}
                <span className="ml-auto shrink-0 text-secondary tabular-nums">
                  {stepFact(row.step, finished)}
                </span>
              </div>
            )
          }
          if (row.kind === "cached")
            return (
              <div key={i} className="flex min-w-0 items-center gap-2 px-4 py-1.5 text-tertiary">
                <MinusCircleIcon aria-hidden="true" className="size-3.5" />
                {row.steps.length} 個步驟沿用上次的結果：
                <span className="truncate">
                  {row.steps.map((s) => stepLabel(s.name).title).join("、")}
                </span>
              </div>
            )
          if (row.kind === "error")
            return (
              <div
                key={i}
                data-error
                className="bg-fail-soft px-4 pb-2 font-mono break-words whitespace-pre-wrap text-fail-strong"
                lang="en"
                translate="no"
              >
                {row.text}
              </div>
            )
          if (row.kind === "note")
            return (
              <div key={i} className="flex items-center gap-1 px-4 text-tertiary">
                {row.running ? <LoadingDots /> : null}
                {row.text}
              </div>
            )
          return (
            <div
              key={i}
              className={cn(
                "px-4 font-mono whitespace-pre-wrap text-main last:pb-2",
                row.failed && "bg-fail-soft",
              )}
              translate="no"
            >
              {row.text}
            </div>
          )
        })}
      </div>
    </div>
  )
}

function PhaseRowD({ phase, finished, last }: { phase: Phase; finished: boolean; last: boolean }) {
  const has = phase.steps.length > 0 || phase.lines.length > 0 || !!phase.error
  const [open, setOpen] = useState(phase.state === "failed" || phase.state === "running")
  const dim = phase.state === "waiting" || phase.state === "skipped"
  return (
    <li className="relative flex min-w-0 gap-3 pb-4 last:pb-0">
      {last ? null : (
        <span aria-hidden="true" className="absolute top-6 bottom-1 left-2 border-l border-main" />
      )}
      <span className="mt-0.5 flex w-4 shrink-0 justify-center">
        <PhaseIcon state={phase.state} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <button
          type="button"
          disabled={!has}
          onClick={() => setOpen(!open)}
          className="flex min-w-0 items-baseline gap-3 text-left disabled:cursor-default"
        >
          <span
            className={cn("shrink-0 text-sm font-medium", dim ? "text-secondary" : "text-main")}
          >
            {phase.title}
          </span>
          <span
            className={cn(
              "min-w-0 truncate text-sm",
              phase.state === "failed" ? "text-fail-strong" : "text-secondary",
            )}
          >
            {phase.summary}
          </span>
          <span className="ml-auto flex shrink-0 items-center gap-1 text-xs text-secondary tabular-nums">
            {seconds(phase.seconds)}
            {has ? (
              open ? (
                <CaretDownIcon aria-hidden="true" className="size-3" />
              ) : (
                <CaretRightIcon aria-hidden="true" className="size-3" />
              )
            ) : null}
          </span>
        </button>
        {open && has ? <PhaseLogD phase={phase} finished={finished} /> : null}
      </div>
    </li>
  )
}

export function VariantD({ project, run, build, newest, rawLog }: RecordProps) {
  const { steps, phases, finished } = usePhases(project, run, build)
  const [open, setOpen] = useState(newest && (!finished || run.phase === "Failed"))
  if (steps.isPending || steps.isError) return <Loading error={steps.error} />
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-3">
      <button type="button" onClick={() => setOpen(!open)} className="min-w-0 text-left">
        <ProgressD phases={phases} finished={finished} />
      </button>
      <Button
        variant="ghost"
        size="xs"
        className="-mt-1 -ml-2 self-start"
        onClick={() => setOpen(!open)}
      >
        {open ? "收起細項" : "展開細項"}
        {open ? (
          <CaretDownIcon aria-hidden="true" className="size-3" />
        ) : (
          <CaretRightIcon aria-hidden="true" className="size-3" />
        )}
      </Button>
      {open ? (
        <>
          <ol className="flex min-w-0 flex-col">
            {phases.map((p, i) => (
              <PhaseRowD key={p.key} phase={p} finished={finished} last={i === phases.length - 1} />
            ))}
          </ol>
          {rawLog}
        </>
      ) : null}
    </div>
  )
}
