// The lines of a log with their filter by level, chart and count.
import { useVirtualizer } from "@tanstack/react-virtual"
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react"
import ArrowDownIcon from "~icons/ph/arrow-down"

import { Histogram, Segmented } from "@/components/bits"
import { useI18n, useT } from "@/i18n"
import { parseAnsi } from "@/lib/ansi"
import { cn } from "@/lib/utils"
import { logTone } from "@/model/severity"
import {
  chartOf,
  countLevels,
  matchLines,
  parseLine,
  type Line,
  type Severity,
} from "@/routes/service/log-lines"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"

export type Level = "all" | Exclude<Severity, "debug">

/** How the lines show, whichever run they are from. */
export interface LogLook {
  filter: string
  level: Level
  onLevel: (level: Level) => void
  wrap: boolean
  timestamps: boolean
  /** The lines on screen, for the download in the toolbar. */
  linesRef: RefObject<string[] | undefined>
}

const toneBg = { fail: "bg-fail", warn: "bg-warn" } as const

const severityBar = (severity: Severity) => {
  const tone = logTone[severity]
  return tone ? toneBg[tone] : "bg-transparent"
}

export function LogView({
  lines: rawLines,
  sources,
  status,
  filter,
  level,
  onLevel,
  wrap,
  timestamps,
  linesRef,
  during,
}: {
  lines: string[]
  sources?: string[]
  status: ReactNode
  /** The time to mark, in milliseconds: its lines are highlighted, and the first is in view. */
  during?: [from: number, to: number]
} & LogLook) {
  const t = useT()
  const [stick, setStick] = useState(!during)
  const lines = rawLines.map((raw, i) => parseLine(raw, sources?.[i]))
  const matching = matchLines(lines, filter)
  const shown = level === "all" ? matching : matching.filter((line) => levelOf(line) === level)

  useEffect(() => {
    linesRef.current = rawLines
    return () => {
      linesRef.current = undefined
    }
  }, [rawLines, linesRef])

  return (
    <>
      <div className="flex flex-col gap-2 border-b border-main px-3 py-2">
        <Levels lines={matching} level={level} onLevel={onLevel} />
        <Chart lines={lines} matching={matching} />
      </div>
      {shown.length === 0 ? (
        <NoLines written={rawLines.length > 0} />
      ) : (
        <Lines
          lines={shown}
          wrap={wrap}
          timestamps={timestamps}
          stick={stick}
          onStick={setStick}
          during={during}
        />
      )}
      <div className="flex min-h-9 flex-wrap items-center gap-x-3 border-t border-main px-3 py-1 text-xs text-secondary tabular-nums">
        <span>{t("logs.count", shown.length)}</span>
        {filter.trim() ? <span>{t("logs.of", lines.length)}</span> : null}
        <span className="ml-auto flex items-center gap-1">
          {stick || shown.length === 0 ? null : (
            <Button variant="outline" size="xs" onClick={() => setStick(true)}>
              <ArrowDownIcon aria-hidden="true" data-icon="inline-start" />
              {t("logs.jump")}
            </Button>
          )}
          {status}
        </span>
      </div>
    </>
  )
}

const levelOf = (line: Line) => (line.severity === "debug" ? "info" : line.severity)

function Levels({
  lines,
  level,
  onLevel,
}: {
  lines: Line[]
  level: Level
  onLevel: (level: Level) => void
}) {
  const t = useT()
  const counts = countLevels(lines)
  const option = (value: Level, label: string, count: number, dot?: string) => ({
    value,
    label: (
      <>
        {dot ? <span className={cn("size-1.5 rounded-xs", dot)} aria-hidden="true" /> : null}
        {label}
        <span className="font-normal text-tertiary tabular-nums">{count}</span>
      </>
    ),
  })
  return (
    <div className="flex overflow-x-auto">
      <Segmented
        label={t("logs.level")}
        value={level}
        onChange={onLevel}
        options={[
          option("all", t("common.all"), lines.length),
          option("error", t("logs.error"), counts.error, severityBar("error")),
          option("warn", t("logs.warn"), counts.warn, severityBar("warn")),
          option("info", t("logs.info"), counts.info + counts.debug, "bg-foreground/30"),
        ]}
      />
    </div>
  )
}

function Chart({ lines, matching }: { lines: Line[]; matching: Line[] }) {
  const { locale, timeZone } = useI18n()
  const { buckets, span } = chartOf(lines, matching)
  const short = span !== undefined && span.to - span.from < 5 * 60_000
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: short ? "2-digit" : undefined,
    hour12: false,
    timeZone,
  })
  return (
    <Histogram
      buckets={buckets}
      height="h-8"
      labels={span ? [clock.format(span.from), clock.format(span.to)] : undefined}
    />
  )
}

function NoLines({ written }: { written: boolean }) {
  const t = useT()
  return (
    <Empty size="sm" className="flex-1">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind={written ? "no-results" : "empty"} seed="logs" className="w-24" />
        </EmptyMedia>
        <EmptyDescription>{t(written ? "logs.noMatch" : "logs.empty")}</EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}

function Lines({
  lines,
  wrap,
  timestamps,
  stick,
  onStick,
  during,
}: {
  during?: [from: number, to: number]
  lines: Line[]
  wrap: boolean
  timestamps: boolean
  /** Keeps the newest line in view. */
  stick: boolean
  onStick: (stick: boolean) => void
}) {
  "use no memo" // TanStack Virtual's instance is mutable; the React Compiler must not memoise it.
  const t = useT()
  const { locale, timeZone } = useI18n()
  const scroller = useRef<HTMLDivElement>(null)
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
    timeZone,
  })
  // oxlint-disable-next-line react/incompatible-library -- this component opts out of the compiler
  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => 20,
    overscan: 20,
  })
  const height = virtualizer.getTotalSize()
  const marked = ({ time }: Line) =>
    during !== undefined && time !== undefined && time >= during[0] && time <= during[1]
  const first = lines.findIndex(marked)

  useEffect(() => {
    if (first >= 0) virtualizer.scrollToIndex(Math.max(first - 3, 0), { align: "start" })
  }, [first, virtualizer])

  useEffect(() => {
    const element = scroller.current
    if (stick && element) element.scrollTop = element.scrollHeight
  }, [height, stick])

  const onScroll = () => {
    const element = scroller.current
    if (!element) return
    const atBottom = element.scrollHeight - element.scrollTop - element.clientHeight < 24
    if (atBottom !== stick) onStick(atBottom)
  }

  return (
    <div
      ref={scroller}
      onScroll={onScroll}
      role="log"
      aria-label={t("logs.lines")}
      aria-live="off"
      // A scrollable region must take focus so it can be scrolled with the keyboard (WCAG 2.1.1).
      // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex
      tabIndex={0}
      className="relative min-h-0 flex-1 overflow-auto py-1 font-mono text-xs leading-5 outline-none"
    >
      <div
        className={cn("relative h-(--total)", wrap ? "w-full" : "w-max min-w-full")}
        style={{ "--total": `${height}px` }}
      >
        {virtualizer.getVirtualItems().map((item) => {
          const line = lines[item.index]
          return line ? (
            <div
              key={item.key}
              data-index={item.index}
              ref={virtualizer.measureElement}
              className={cn(
                "absolute top-0 left-0 flex min-w-full translate-y-(--start) gap-3 pr-4 hover:bg-hover",
                wrap ? "w-full whitespace-pre-wrap break-all" : "w-max whitespace-pre",
                during && (marked(line) ? "bg-muted" : "text-muted-foreground"),
                line.severity === "error" && "bg-fail/[0.04]",
              )}
              style={{ "--start": `${item.start}px` }}
            >
              <LineText line={line} clock={timestamps ? clock : undefined} />
            </div>
          ) : null
        })}
      </div>
    </div>
  )
}

function LineText({ line, clock }: { line: Line; clock?: Intl.DateTimeFormat }) {
  return (
    <>
      <span
        className={cn("w-0.75 shrink-0 self-stretch", severityBar(line.severity))}
        aria-hidden="true"
      />
      {clock && line.time !== undefined ? (
        <span className="shrink-0 text-muted-foreground select-none">
          {clock.format(line.time)}
        </span>
      ) : null}
      {line.source ? (
        <span className="shrink-0 text-muted-foreground select-none" translate="no">
          {line.source}
        </span>
      ) : null}
      <span className="min-w-0">
        {parseAnsi(line.raw).map((segment) =>
          segment.className ? (
            <span key={segment.start} className={segment.className}>
              {segment.text}
            </span>
          ) : (
            segment.text
          ),
        )}
      </span>
    </>
  )
}
