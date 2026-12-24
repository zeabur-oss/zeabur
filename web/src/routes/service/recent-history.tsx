// What happened lately and what it did to memory and CPU, on one time axis. Without a metrics
// store: what the cluster itself still knows, newest first.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useState, type PointerEvent, type ReactNode } from "react"

import { historyQuery } from "@/api/queries"
import { Ago, Hint, Segmented } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { Refused } from "@/components/refused"
import { Section } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatDate, formatTime } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { resourceOf, unreadError } from "@/lib/status"
import { cn } from "@/lib/utils"
import {
  firstSample,
  placeOf,
  recentRanges,
  startsLate,
  type RecentRange,
  type Span,
} from "@/model/recent"
import type { Health } from "@/model/service"
import {
  historyState,
  limitOver,
  nearLimit,
  podsAtEnd,
  seriesOf,
  total,
  type Amount,
  type HistoryState,
  type ServiceMetrics,
} from "@/model/usage"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const LaneChart = lazy(() => import("@/routes/service/lane-chart"))

/** Something that happened: a deployment, a backup, a replica that started again. */
export interface Happened {
  id: string
  /** Unset when the cluster does not say when. */
  at?: string
  title: string
  meta?: ReactNode
  tone: Health
  action?: ReactNode
  onOpen?: () => void
}

/** The happenings with a lane of their own on the axis. */
export interface EventLane {
  label: string
  items: Happened[]
  /** Said when nothing happened in the range, which it is given in words. */
  empty: (range: string) => string
  /** The cluster keeps no list at all, whatever the range. */
  none?: string
  /** The list begins here: what came before is not known. */
  since?: string | null
  sinceNote?: (date: string) => string
  /** The list could not be read, which is not the same as empty. */
  failed?: string
}

type Workload = { kind: string; name: string }

/** The recent history of `workload`, and whether the metrics store has it. */
export function useRecentHistory(
  project: string,
  workload: Workload | undefined,
  failing: boolean,
) {
  const [chosen, setRange] = useState<RecentRange>()
  const range = chosen ?? (failing ? "1h" : "7d")
  const query = useQuery({
    ...historyQuery(project, workload?.kind ?? "", workload?.name ?? "", range),
    enabled: workload !== undefined,
    placeholderData: keepPreviousData,
  })
  const state: HistoryState = workload ? historyState(query.data, query.isError) : "not-installed"
  return { range, setRange, state, metrics: query.data }
}

export type Recent = ReturnType<typeof useRecentHistory>

export function RecentHistory({
  recent,
  lane,
  stops,
  limits,
  notes = [],
  action,
}: {
  recent: Recent
  lane: EventLane
  /** What the cluster keeps of restarts itself: the last one of each container. */
  stops: Happened[]
  /** What one replica is limited to. */
  limits: Amount
  /** What the history can't say. */
  notes?: (string | undefined)[]
  action?: ReactNode
}) {
  const t = useT()
  const { state, metrics } = recent
  return (
    <Section id="recent" title={t("recent.title")} action={action}>
      {state === "loading" ? (
        <div className="px-5 py-4">
          <LoadingRows label={t("common.loading")} rows={3} />
        </div>
      ) : metrics && (state === "installed" || state === "empty") ? (
        <Lanes recent={recent} metrics={metrics} lane={lane} limits={limits} notes={notes} />
      ) : (
        <>
          <StoreUnread state={state} metrics={metrics} />
          <HappenedList lane={lane} stops={stops} notes={notes} />
        </>
      )}
    </Section>
  )
}

/** The store is there and its history could not be read. */
function StoreUnread({ state, metrics }: { state: HistoryState; metrics?: ServiceMetrics }) {
  const t = useT()
  const error = metrics && unreadError(metrics.samples)
  if (state === "refused" && error)
    return (
      <div className="px-5 py-3">
        <Refused
          refusal="unreadable"
          what={t("usage.whatHistory")}
          missing={[`get ${resourceOf(error)}`]}
          line
        />
      </div>
    )
  if (state !== "failed") return null
  return (
    <p className="flex items-center gap-2 px-5 py-3 type-body text-secondary">
      <StatusDot health="warn" />
      {t("recent.storeFailed")}
      {error ? (
        <Hint label={t("problem.detail")}>
          <span className="font-mono" translate="no">
            {error.message}
          </span>
        </Hint>
      ) : null}
    </p>
  )
}

const LISTED = 6

function HappenedList({
  lane,
  stops,
  notes,
}: {
  lane: EventLane
  stops: Happened[]
  notes: (string | undefined)[]
}) {
  const t = useT()
  const { locale } = useI18n()
  const items = [...lane.items, ...stops]
    .toSorted((a, b) => (b.at ?? "").localeCompare(a.at ?? ""))
    .slice(0, LISTED)
  const said = [
    lane.since ? lane.sinceNote?.(formatDate(lane.since, locale)) : undefined,
    stops.length > 0 ? t("recent.lastStopOnly") : undefined,
    ...notes,
  ]
  return (
    <>
      {lane.failed ? (
        <p className="flex items-center gap-2 px-5 py-3 type-body text-secondary">
          <StatusDot health="warn" />
          {lane.failed}
        </p>
      ) : null}
      {items.length > 0 ? (
        <div className="px-5 py-4">
          <Timeline>
            {items.map((item) => (
              <TimelineItem
                key={item.id}
                tone={item.tone}
                title={item.title}
                time={item.at ? <Ago iso={item.at} /> : undefined}
                meta={item.meta}
                actions={item.action}
              />
            ))}
          </Timeline>
        </div>
      ) : lane.failed ? null : (
        <p className="px-5 py-3 type-body text-secondary">{lane.none ?? t("recent.nothing")}</p>
      )}
      <Notes notes={said} />
    </>
  )
}

function Notes({ notes }: { notes: (string | undefined)[] }) {
  const said = notes.filter((note) => note !== undefined)
  if (said.length === 0) return null
  return (
    <ul className="flex flex-col gap-1 px-5 py-3 type-meta text-secondary">
      {said.map((note) => (
        <li key={note}>{note}</li>
      ))}
    </ul>
  )
}

/** A share of the axis, for the custom property `left-(--x)` and `w-(--x)` read. */
const percent = (share: number) => `${(share * 100).toFixed(2)}%`

function Lanes({
  recent: { range, setRange },
  metrics,
  lane,
  limits,
  notes,
}: {
  recent: Recent
  metrics: ServiceMetrics
  lane: EventLane
  limits: Amount
  notes: (string | undefined)[]
}) {
  const t = useT()
  const { locale } = useI18n()
  const f = useQuantityFormat()
  const [over, setOver] = useState<number>()
  const { times, cpu, memory } = seriesOf(metrics)
  const span: Span = { from: times[0] ?? 0, to: times.at(-1) ?? 1 }
  const words = t(`usage.rangeLong.${metrics.range}`)
  const inSpan = (at: number) => at >= span.from && at <= span.to
  const events = lane.items.flatMap((item) => {
    const at = item.at ? Date.parse(item.at) / 1000 : undefined
    return at !== undefined && inSpan(at) ? [{ ...item, x: placeOf(span, at) }] : []
  })
  const restarts = (metrics.restarts ?? []).map((r) => ({ ...r, x: placeOf(span, r.at) }))
  const eventsFrom = startsLate(span, lane.since)
  // A service younger than the range has no samples from before it: nothing is missing.
  const young = !lane.since && lane.items.some((i) => i.at && inSpan(Date.parse(i.at) / 1000))
  const samplesFrom = young ? undefined : startsLate(span, firstSample(metrics), 2 * metrics.step)
  const pods = Math.max(podsAtEnd(memory), 1)
  const index = over === undefined ? undefined : Math.round(over * (times.length - 1))
  const overTime = index === undefined ? undefined : times[index]
  const near = over === undefined ? [] : restarts.filter((r) => Math.abs(r.x - over) < 0.01)
  const oom = restarts.filter((r) => r.oomKilled).length

  const plot = (until: string | undefined, children: ReactNode) => (
    <Plot
      marks={events.map((e) => e.x)}
      over={over}
      unknown={until ? placeOf(span, Date.parse(until) / 1000) : undefined}
      onOver={setOver}
    >
      {children}
    </Plot>
  )
  const metric = (kind: "cpu" | "memory") => {
    const series = kind === "cpu" ? cpu : memory
    const { values } = total(series)
    const format = kind === "cpu" ? f.cpu : f.memory
    const limit = limits[kind] === undefined ? undefined : limits[kind] * pods
    const now = values.findLast((v) => v !== null) ?? undefined
    const shown = index === undefined ? now : (values[index] ?? undefined)
    const label = t(kind === "cpu" ? "resources.cpu" : "resources.memory")
    return (
      <Lane
        label={label}
        value={
          <>
            {kind === "memory" && index === undefined && nearLimit(now, limit) ? (
              <StatusDot health="warn" />
            ) : null}
            {shown === undefined ? "—" : format(shown)}
          </>
        }
        detail={limit === undefined ? t("usage.noMax") : t("usage.maxWord", format(limit))}
      >
        {plot(
          samplesFrom,
          now === undefined ? (
            <p className="py-3 type-body text-tertiary">{t("recent.noSamples", words)}</p>
          ) : (
            <Suspense fallback={<Skeleton className="h-20 w-full" />}>
              <LaneChart
                times={times}
                values={values}
                limits={limits[kind] === undefined ? undefined : limitOver(series, limits[kind])}
                label={t("recent.laneLabel", label, words, format(now))}
              />
            </Suspense>
          ),
        )}
      </Lane>
    )
  }
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 px-5 py-3">
        <Segmented
          label={t("usage.range")}
          value={range}
          onChange={setRange}
          options={recentRanges.map((r) => ({ value: r, label: t(`usage.range.${r}`) }))}
        />
        <p className="type-meta text-secondary tabular-nums">
          {overTime === undefined
            ? t("recent.latest")
            : [
                formatTime(new Date(overTime * 1000).toISOString(), locale),
                ...near.map((r) => t(r.oomKilled ? "usage.markerOom" : "usage.markerRestart")),
              ].join(t("common.sep"))}
        </p>
      </div>
      <Lane label={lane.label}>
        {plot(eventsFrom, <EventMarks lane={lane} events={events} range={words} />)}
      </Lane>
      <Lane
        label={t("metric.restarts")}
        value={metrics.restarts ? t("recent.times", restarts.length) : undefined}
        detail={oom > 0 ? t("recent.oomTimes", oom) : undefined}
      >
        {plot(
          samplesFrom,
          metrics.restarts ? (
            restarts.length > 0 ? (
              <div className="h-12">
                {restarts.map((r) => (
                  <RestartMark key={`${r.pod}@${r.at}`} x={r.x} oom={r.oomKilled} />
                ))}
              </div>
            ) : (
              <p className="py-3 type-body text-tertiary">{t("recent.noRestarts", words)}</p>
            )
          ) : (
            <p className="flex items-center gap-1.5 py-3 type-body text-tertiary">
              {t("usage.restartsUnknown")}
              <Hint label={t("usage.restartsUnknown")}>{t("usage.restartsUnknownHint")}</Hint>
            </p>
          ),
        )}
      </Lane>
      {metric("memory")}
      {metric("cpu")}
      <Axis span={span} />
      <Notes
        notes={[
          eventsFrom ? lane.sinceNote?.(formatDate(eventsFrom, locale)) : undefined,
          samplesFrom ? t("recent.samplesSince", formatTime(samplesFrom, locale)) : undefined,
          ...notes,
        ]}
      />
    </>
  )
}

/** A lane's name and figure, at the facts' label column, and its plot. */
function Lane({
  label,
  value,
  detail,
  children,
}: {
  label: string
  value?: ReactNode
  detail?: string
  children: ReactNode
}) {
  return (
    <div className="flex min-w-0 gap-x-4 px-5 max-sm:flex-col">
      <div className="flex shrink-0 gap-x-2 py-2.5 type-body max-sm:items-baseline max-sm:pb-0 sm:w-fact-label sm:flex-col sm:justify-center">
        <span className="text-secondary">{label}</span>
        {value === undefined ? null : (
          <span className="flex items-center gap-1.5 font-medium text-main tabular-nums">
            {value}
          </span>
        )}
        {detail ? <span className="type-meta text-tertiary tabular-nums">{detail}</span> : null}
      </div>
      <div className="flex min-w-0 flex-1 flex-col">{children}</div>
    </div>
  )
}

/** The part of a lane on the time axis; what is pointed at shows in every lane. */
function Plot({
  marks,
  over,
  unknown,
  onOver,
  children,
}: {
  marks: number[]
  over?: number
  /** The share of the axis before the history begins. */
  unknown?: number
  onOver: (share: number | undefined) => void
  children: ReactNode
}) {
  const move = (event: PointerEvent<HTMLElement>) => {
    const box = event.currentTarget.getBoundingClientRect()
    onOver(Math.min(1, Math.max(0, (event.clientX - box.left) / box.width)))
  }
  return (
    <div
      className="relative flex flex-1 flex-col justify-center"
      onPointerMove={move}
      onPointerLeave={() => onOver(undefined)}
    >
      {unknown === undefined ? null : (
        <span
          aria-hidden="true"
          className="absolute inset-y-0 left-0 w-(--x) bg-surface-frame"
          style={{ "--x": percent(unknown) }}
        />
      )}
      {marks.map((x) => (
        <span
          key={x}
          aria-hidden="true"
          className="absolute inset-y-0 left-(--x) border-l border-dashed border-strong"
          style={{ "--x": percent(x) }}
        />
      ))}
      {over === undefined ? null : (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-y-0 left-(--x) z-1 border-l border-strong"
          style={{ "--x": percent(over) }}
        />
      )}
      <div className="relative">{children}</div>
    </div>
  )
}

/** The words of an event show while they have this share of the axis to themselves. */
const ROOM = 0.24

function EventMarks({
  lane,
  events,
  range,
}: {
  lane: EventLane
  events: (Happened & { x: number })[]
  range: string
}) {
  const { locale } = useI18n()
  if (lane.failed)
    return (
      <p className="flex items-center gap-2 py-3 type-body text-secondary">
        <StatusDot health="warn" />
        {lane.failed}
      </p>
    )
  if (events.length === 0)
    return <p className="py-3 type-body text-tertiary">{lane.none ?? lane.empty(range)}</p>
  return (
    <ul className="h-12">
      {events.map((event, i) => {
        const next = events[i - 1]?.x ?? 1
        const before = events[i + 1]?.x ?? 0
        const right = next - event.x >= ROOM
        const left = !right && event.x - before >= ROOM * 2
        const when = event.at ? formatTime(event.at, locale) : ""
        const [from, share] = left ? [event.x - ROOM, ROOM] : [event.x, right ? next - event.x : 0]
        return (
          <li
            key={event.id}
            className={cn(
              "absolute inset-y-0 left-(--x) flex w-(--w) items-center",
              left ? "justify-end" : !right && "justify-center",
            )}
            style={{ "--x": percent(from), "--w": percent(share) }}
          >
            <Tooltip content={`${event.title} ${when}`}>
              <button
                type="button"
                onClick={event.onOpen}
                aria-label={`${event.title} ${when}`}
                className={cn(
                  "flex items-center gap-1.5 rounded-md px-1.5 py-1 type-meta font-medium text-main hover:bg-v2-surface-hover",
                  left && "flex-row-reverse",
                  right || left ? "max-w-full min-w-0" : "shrink-0",
                )}
              >
                <StatusDot health={event.tone} className="shrink-0" />
                {right || left ? <span className="truncate">{event.title}</span> : null}
              </button>
            </Tooltip>
          </li>
        )
      })}
    </ul>
  )
}

/** Running out of memory is a triangle and another restart a dot, so shape tells them apart. */
function RestartMark({ x, oom }: { x: number; oom: boolean }) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 12 12"
      className="absolute top-1/2 left-(--x) size-3 -translate-1/2"
      style={{ "--x": percent(x) }}
    >
      {oom ? (
        <path d="M6 1.5L11 10.5H1Z" className="fill-fail" />
      ) : (
        <circle cx="6" cy="6" r="4" className="fill-warn" />
      )}
    </svg>
  )
}

function Axis({ span }: { span: Span }) {
  const t = useT()
  const { locale, timeZone } = useI18n()
  const format = new Intl.DateTimeFormat(
    locale,
    span.to - span.from > 86_400
      ? { month: "numeric", day: "numeric", timeZone }
      : { hour: "2-digit", minute: "2-digit", hour12: false, timeZone },
  )
  const at = (share: number) =>
    format.format(new Date((span.from + (span.to - span.from) * share) * 1000))
  return (
    <div className="flex gap-x-4 px-5 py-2 type-meta text-tertiary tabular-nums">
      <span className="w-fact-label shrink-0 max-sm:hidden" />
      <div className="flex flex-1 justify-between">
        <span>{at(0)}</span>
        <span>{at(0.5)}</span>
        <span>{t("recent.now")}</span>
      </div>
    </div>
  )
}
