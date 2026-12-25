// What happened lately and what it did to memory and CPU, on one time axis. Without a metrics
// store: what the cluster itself still knows, newest first.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useState, type PointerEvent, type ReactNode } from "react"

import { historyQuery } from "@/api/queries"
import { EmptyLine } from "@/components/empty-page"
import { Ago, Hint, Segmented } from "@/components/bits"
import { LineButton } from "@/components/overview-card"
import { LoadingRows } from "@/components/page"
import { Refused } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatDate, formatTime } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { resourceOf, unreadError } from "@/lib/status"
import { cn } from "@/lib/utils"
import {
  samplesSince,
  placeOf,
  recentRanges,
  startsLate,
  type RecentRange,
  type Span,
} from "@/model/recent"
import type { Health } from "@/model/service"
import {
  historyState,
  limitAt,
  limitOver,
  nearLimit,
  seriesOf,
  total,
  type Amount,
  type HistoryState,
  type Series,
  type ServiceMetrics,
} from "@/model/usage"
import { Group } from "@/components/group"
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
  created,
  notes = [],
  action,
}: {
  recent: Recent
  lane: EventLane
  /** What the cluster keeps of restarts itself: the last one of each container. */
  stops: Happened[]
  /** What one replica is limited to. */
  limits: Amount
  /** When it was created: it has no measurements from before that. */
  created?: string | null
  /** What the history can't say. */
  notes?: (string | undefined)[]
  action?: ReactNode
}) {
  const t = useT()
  const { state, metrics } = recent
  return (
    <Group id="recent" title={t("recent.title")} action={action}>
      {state === "loading" ? (
        <div className="px-4 py-4">
          <LoadingRows label={t("common.loading")} rows={3} />
        </div>
      ) : metrics && (state === "installed" || state === "empty") ? (
        <Lanes
          recent={recent}
          metrics={metrics}
          lane={lane}
          limits={limits}
          created={created}
          notes={notes}
        />
      ) : (
        <>
          <StoreUnread state={state} metrics={metrics} />
          <HappenedList lane={lane} stops={stops} notes={notes} />
        </>
      )}
    </Group>
  )
}

/** The store is there and its history could not be read. */
function StoreUnread({ state, metrics }: { state: HistoryState; metrics?: ServiceMetrics }) {
  const t = useT()
  const error = metrics && unreadError(metrics.samples)
  if (state === "refused" && error)
    return (
      <div className="px-4 py-3">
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
    <p className="flex items-center gap-2 px-4 py-3 type-body text-secondary">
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
        <p className="flex items-center gap-2 px-4 py-3 type-body text-secondary">
          <StatusDot health="warn" />
          {lane.failed}
        </p>
      ) : null}
      {items.length > 0 ? (
        <div className="px-4 py-4">
          <Timeline>
            {items.map((item) => (
              <TimelineItem
                key={item.id}
                tone={item.tone}
                title={
                  item.onOpen ? (
                    <LineButton onClick={item.onOpen}>{item.title}</LineButton>
                  ) : (
                    item.title
                  )
                }
                time={item.at ? <Ago iso={item.at} /> : undefined}
                meta={item.meta}
                actions={item.action}
              />
            ))}
          </Timeline>
        </div>
      ) : lane.failed ? null : (
        <EmptyLine>{lane.none ?? t("recent.nothing")}</EmptyLine>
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
  created,
  notes,
}: {
  recent: Recent
  metrics: ServiceMetrics
  lane: EventLane
  limits: Amount
  created?: string | null
  notes: (string | undefined)[]
}) {
  const t = useT()
  const { locale } = useI18n()
  const [over, setOver] = useState<number>()
  const { times, cpu, memory } = seriesOf(metrics)
  const span: Span = { from: times[0] ?? 0, to: times.at(-1) ?? 1 }
  const words = t(`usage.rangeLong.${metrics.range}`)
  const events = lane.items.flatMap((item) => {
    const x = item.at ? placeOf(span, Date.parse(item.at) / 1000) : -1
    return x >= 0 && x <= 1 ? [{ ...item, x }] : []
  })
  const restarts = metrics.restarts?.map((r) => ({ ...r, x: placeOf(span, r.at) }))
  const eventsFrom = startsLate(span, lane.since)
  const samplesFrom = samplesSince(span, metrics, created)
  const at = over === undefined ? undefined : Math.round(over * (times.length - 1))

  const plot = (from: string | undefined, children: ReactNode) => (
    <Plot
      marks={events.map((e) => e.x)}
      over={over}
      unknown={from ? placeOf(span, Date.parse(from) / 1000) : undefined}
      onOver={setOver}
    >
      {children}
    </Plot>
  )
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-3">
        <Segmented
          label={t("usage.range")}
          value={range}
          onChange={setRange}
          options={recentRanges.map((r) => ({ value: r, label: t(`usage.range.${r}`) }))}
        />
        <PointedAt
          time={at === undefined ? undefined : times[at]}
          over={over}
          restarts={restarts}
        />
      </div>
      <Lane label={lane.label}>
        {plot(eventsFrom, <EventMarks lane={lane} events={events} range={words} />)}
      </Lane>
      <RestartLane restarts={restarts}>{(marks) => plot(samplesFrom, marks)}</RestartLane>
      {(["memory", "cpu"] as const).map((kind) => (
        <MetricLane
          key={kind}
          kind={kind}
          times={times}
          series={kind === "cpu" ? cpu : memory}
          limit={limits[kind]}
          at={at}
          range={words}
        >
          {(chart) => plot(samplesFrom, chart)}
        </MetricLane>
      ))}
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

/** What CPU or memory is called, and how its amounts are written. */
export function useResource(kind: "cpu" | "memory") {
  const t = useT()
  const { cpu, memory } = useQuantityFormat()
  return kind === "cpu"
    ? { label: t("resources.cpu"), means: t("explain.cpu"), format: cpu }
    : { label: t("resources.memory"), means: t("explain.memory"), format: memory }
}

/** A warning dot when memory is close to its limit; CPU at its limit only gets slower. */
export function NearLimit({
  kind,
  used,
  limit,
}: {
  kind: "cpu" | "memory"
  used?: number
  limit?: number
}) {
  return kind === "memory" && nearLimit(used, limit) ? <StatusDot health="warn" /> : null
}

type PlacedRestart = NonNullable<ServiceMetrics["restarts"]>[number] & { x: number }

/** The time pointed at, and why a replica started again there. */
function PointedAt({
  time,
  over,
  restarts = [],
}: {
  time?: number
  over?: number
  restarts?: PlacedRestart[]
}) {
  const t = useT()
  const { locale } = useI18n()
  const near = over === undefined ? [] : restarts.filter((r) => Math.abs(r.x - over) < 0.01)
  return (
    <p className="text-xs text-secondary tabular-nums">
      {time === undefined
        ? t("recent.latest")
        : [
            formatTime(new Date(time * 1000).toISOString(), locale),
            ...near.map((r) => t(r.oomKilled ? "usage.markerOom" : "usage.markerRestart")),
          ].join(t("common.sep"))}
    </p>
  )
}

function RestartLane({
  restarts,
  children,
}: {
  /** Unset when the store does not count them. */
  restarts?: PlacedRestart[]
  children: (marks: ReactNode) => ReactNode
}) {
  const t = useT()
  if (!restarts)
    return (
      <Lane label={t("metric.restarts")}>
        {children(
          <p className="flex h-11 items-center gap-1.5 text-xs text-tertiary">
            {t("usage.restartsUnknown")}
            <Hint label={t("usage.restartsUnknown")}>{t("usage.restartsUnknownHint")}</Hint>
          </p>,
        )}
      </Lane>
    )
  if (restarts.length === 0) return null
  const oom = restarts.filter((r) => r.oomKilled).length
  return (
    <Lane
      label={t("pod.restarts", restarts.length)}
      detail={oom > 0 ? t("recent.oomTimes", oom) : undefined}
    >
      {children(
        <div className="h-11">
          {restarts.map((r) => (
            <RestartMark key={`${r.pod}@${r.at}`} x={r.x} oom={r.oomKilled} />
          ))}
        </div>,
      )}
    </Lane>
  )
}

function MetricLane({
  kind,
  times,
  series,
  limit: each,
  at,
  range,
  children,
}: {
  kind: "cpu" | "memory"
  times: number[]
  series: Series[]
  /** What one replica is limited to. */
  limit?: number
  /** The time pointed at, else the latest is said. */
  at?: number
  range: string
  children: (chart: ReactNode) => ReactNode
}) {
  const t = useT()
  const { label, format } = useResource(kind)
  const { values } = total(series)
  const limit = each && limitAt(series, each, at)
  const now = values.findLast((v) => v !== null) ?? undefined
  const shown = at === undefined ? now : (values[at] ?? undefined)
  return (
    <Lane
      label={label}
      value={
        <>
          <NearLimit kind={kind} used={shown} limit={limit} />
          {shown === undefined ? "—" : format(shown)}
        </>
      }
      detail={limit === undefined ? t("usage.noMax") : t("usage.maxWord", format(limit))}
    >
      {children(
        now === undefined ? (
          <p className="flex h-20 items-center text-xs text-tertiary">
            {t("recent.noSamples", range)}
          </p>
        ) : (
          <Suspense fallback={<Skeleton className="h-20 w-full" />}>
            <LaneChart
              times={times}
              values={values}
              limits={each === undefined ? undefined : limitOver(series, each)}
              label={t("recent.laneLabel", label, range, format(now))}
            />
          </Suspense>
        ),
      )}
    </Lane>
  )
}

const lane = "flex min-w-0 flex-col px-5 @xl:flex-row @xl:gap-4"

/** A lane's name and figure, and its plot. */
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
    <div className={lane}>
      <div className="flex shrink-0 items-baseline justify-between gap-2 pt-3 @xl:w-36 @xl:flex-col @xl:items-start @xl:justify-center @xl:gap-0.5 @xl:py-2">
        <span className="text-sm text-secondary">{label}</span>
        {value === undefined && !detail ? null : (
          <span className="flex items-baseline gap-2 @xl:flex-col @xl:gap-0.5">
            {value === undefined ? null : (
              <span className="flex items-center gap-2 text-sm font-medium text-main tabular-nums">
                {value}
              </span>
            )}
            {detail ? <span className="text-xs text-tertiary tabular-nums">{detail}</span> : null}
          </span>
        )}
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
          className="absolute inset-y-0 left-0 w-(--x) bg-surface-page"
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

type PlacedEvent = Happened & { x: number }

function EventMarks({
  lane,
  events,
  range,
}: {
  lane: EventLane
  events: PlacedEvent[]
  range: string
}) {
  if (lane.failed)
    return (
      <p className="flex h-11 items-center gap-2 text-sm text-secondary">
        <StatusDot health="warn" />
        {lane.failed}
      </p>
    )
  if (events.length === 0)
    return (
      <p className="flex h-11 items-center text-xs text-tertiary">
        {lane.none ?? lane.empty(range)}
      </p>
    )
  return (
    <ul className="h-11">
      {events.map((event, i) => (
        <EventMark
          key={event.id}
          event={event}
          after={events[i - 1]?.x ?? 1}
          before={events[i + 1]?.x ?? 0}
        />
      ))}
    </ul>
  )
}

/** The side of its mark a label has room on, and the part of the axis it may take. */
function roomFor(x: number, before: number, after: number) {
  if (after - x >= ROOM) return { side: "right", from: x, share: after - x }
  if (x - before >= ROOM * 2) return { side: "left", from: x - ROOM, share: ROOM }
  return { from: x, share: 0 }
}

function EventMark({
  event,
  before,
  after,
}: {
  event: PlacedEvent
  /** Where the events next to it are. */
  before: number
  after: number
}) {
  const { side, from, share } = roomFor(event.x, before, after)
  return (
    <li
      key={event.id}
      className={cn(
        "absolute inset-y-0 left-(--x) flex w-(--w) items-center",
        side === "left" && "justify-end",
        !side && "justify-center",
      )}
      style={{ "--x": percent(from), "--w": percent(share) }}
    >
      <EventButton event={event} side={side} />
    </li>
  )
}

/** Named where there is room, else a dot. */
function EventButton({ event, side }: { event: PlacedEvent; side?: string }) {
  const { locale } = useI18n()
  const name = event.at ? `${event.title} ${formatTime(event.at, locale)}` : event.title
  const marked = !side || event.tone === "fail" || event.tone === "warn"
  return (
    <Tooltip content={name}>
      <button
        type="button"
        onClick={event.onOpen}
        aria-label={name}
        className={cn(
          "flex items-center gap-1.5 rounded-md bg-card px-1.5 py-0.5 text-xs font-medium text-main transition-colors hover:bg-v2-surface-hover",
          side === "left" && "flex-row-reverse",
          side ? "mx-1 max-w-full min-w-0" : "shrink-0",
        )}
      >
        {marked ? <StatusDot health={event.tone} className="shrink-0" /> : null}
        {side ? <span className="truncate">{event.title}</span> : null}
      </button>
    </Tooltip>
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
    <div className="flex gap-4 px-5 py-2 text-xs text-tertiary tabular-nums">
      <span className="hidden w-36 shrink-0 @xl:block" />
      <div className="flex flex-1 justify-between">
        <span>{at(0)}</span>
        <span>{at(0.5)}</span>
        <span>{t("recent.now")}</span>
      </div>
    </div>
  )
}
