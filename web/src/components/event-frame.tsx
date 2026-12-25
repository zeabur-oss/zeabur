// The events of a service, a database, an object store or the cluster: one row for each cause in
// one frame, which ends with how long Kubernetes keeps them.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import PulseIcon from "~icons/ph/pulse"
import XIcon from "~icons/ph/x"

import { unreadWhy, isUnread, type Schemas } from "@/api/client"
import { eventsQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedKinds } from "@/components/refused"
import { FoldedRows } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { serviceEventRows, eventWord, type EventRow } from "@/model/events"
import { severity } from "@/model/severity"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Term } from "@zeabur-oss/design-system/components/term"

/** Rows drawn before "more" opens the rest. */
const SHOWN = 100

export function EventFrame({
  toolbar,
  note,
  busy,
  onRefresh,
  children,
}: {
  toolbar?: ReactNode
  /** What the list cannot hold. */
  note?: ReactNode
  busy: boolean
  onRefresh: () => void
  children: ReactNode
}) {
  const t = useT()
  return (
    <section
      aria-label={t("tab.events")}
      className="@container flex min-h-0 flex-col overflow-hidden rounded-xl border border-v2-border bg-card max-lg:shrink-0"
    >
      {toolbar ? (
        <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-main p-3">
          {toolbar}
        </div>
      ) : null}
      <div className="flex min-h-0 flex-col overflow-y-auto">{children}</div>
      <div className="flex min-h-9 shrink-0 flex-wrap items-center gap-x-3 border-t border-main px-3 py-1 text-xs text-secondary">
        <span className="min-w-0 flex-1">{note}</span>
        <Button variant="ghost" size="xs" onClick={onRefresh} disabled={busy} aria-busy={busy}>
          <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
          {t("logs.refresh")}
        </Button>
      </div>
    </section>
  )
}

export function EventRows({
  rows,
  children,
}: {
  rows: readonly EventRow[]
  children: (row: EventRow) => ReactNode
}) {
  return (
    <FoldedRows items={rows} limit={SHOWN} keyOf={(row) => row.event.id}>
      {children}
    </FoldedRows>
  )
}

/** What a row says: the cause and whose it is, the cluster's own message, when and how often. */
export function EventFacts({
  row: { event, count, warning },
  title,
  about,
}: {
  row: EventRow
  title: ReactNode
  about?: ReactNode
}) {
  const t = useT()
  const times = count > 1 ? t("clusterEvents.times", count) : undefined
  return (
    <>
      <span className="flex h-5 items-center">
        <StatusDot health={warning ? severity.warningEvent : "idle"} />
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2">
          <span className="sr-only">{warning ? t("events.warning") : t("events.normal")}</span>
          <span className="min-w-0 text-sm font-medium break-words text-main">{title}</span>
          {about ? (
            <span className="flex min-w-0 gap-x-2 type-meta text-secondary">{about}</span>
          ) : null}
        </span>
        <span className="type-mono break-words text-secondary" translate="no">
          {event.note}
        </span>
        <span className="type-meta text-secondary @xl:hidden">
          <Ago iso={event.lastSeenAt} />
          {times ? `${t("common.sep")}${times}` : null}
        </span>
      </span>
      <span className="flex shrink-0 flex-col items-end gap-0.5 type-meta text-secondary tabular-nums @max-xl:hidden">
        <Ago iso={event.lastSeenAt} className="leading-5 text-main" />
        {times}
      </span>
    </>
  )
}

export const eventRowClass = "flex w-full items-start gap-3 px-5 py-3 text-left type-body"

/** The events of one service, database or object store, or of one of its replicas. */
export function ServiceEvents({
  project,
  events,
  pod,
  onAllPods,
  refused,
  picker,
}: {
  project: string
  events: Schemas.EventView[]
  pod?: string
  onAllPods: () => void
  /** The kinds the person may not read, the events among them. */
  refused: Schemas.Status[]
  /** Chooses between these and the logs. */
  picker?: ReactNode
}) {
  const t = useT()
  const read = useQuery(eventsQuery(project))
  const rows = serviceEventRows(eventsOf(events, pod))
  const chosen = pod ? <OnlyPod pod={pod} onClear={onAllPods} /> : null
  const toolbar =
    picker || chosen ? (
      <>
        {picker}
        {chosen}
      </>
    ) : null
  const unread = refused.length > 0 || isUnread(read)
  return (
    <EventFrame
      toolbar={toolbar}
      note={rows.length > 0 ? t("clusterEvents.kept") : undefined}
      busy={read.isFetching}
      onRefresh={() => void read.refetch()}
    >
      {unread ? (
        <UnreadEvents refused={refused} error={unreadWhy(read)} />
      ) : read.isPending ? (
        <div className="p-3">
          <LoadingRows label={t("common.loading")} rows={4} />
        </div>
      ) : (
        <ReadEvents rows={rows} pod={pod} onAllPods={onAllPods} />
      )}
    </EventFrame>
  )
}

function UnreadEvents({ refused, error }: { refused: Schemas.Status[]; error: Error | null }) {
  return (
    <div className="p-4">
      <RefusedKinds errors={refused} />
      {error ? <Problem error={error} /> : null}
    </div>
  )
}

const ServiceEventRow = ({ row }: { row: EventRow }) => (
  <div className={eventRowClass}>
    <EventFacts row={row} title={<Cause row={row} />} about={<Replicas row={row} />} />
  </div>
)

const eventsOf = (events: Schemas.EventView[], pod?: string) =>
  pod
    ? events.filter(({ regarding }) => regarding?.kind === "Pod" && regarding.name === pod)
    : events

function ReadEvents({
  rows,
  pod,
  onAllPods,
}: {
  rows: EventRow[]
  pod?: string
  onAllPods: () => void
}) {
  const t = useT()
  if (rows.length > 0)
    return <EventRows rows={rows}>{(row) => <ServiceEventRow row={row} />}</EventRows>
  return pod ? (
    <NothingFound
      title={t("events.nonePod")}
      clear={t("events.allPods")}
      onClear={onAllPods}
      framed
    />
  ) : (
    <EmptyPage icon={PulseIcon} title={t("events.none")} text={t("events.noneWhat")} framed />
  )
}

/** In plain words, with the cluster's own reason one press away. */
function Cause({ row: { event } }: { row: EventRow }) {
  const t = useT()
  const word = eventWord(event)
  return word ? (
    <Term detail={event.reason}>{t(`event.word.${word}`, "")}</Term>
  ) : (
    <span translate="no">{event.reason}</span>
  )
}

function Replicas({ row: { pods } }: { row: EventRow }) {
  const t = useT()
  const [first, ...rest] = pods
  if (!first) return null
  return rest.length > 0 ? (
    <span>{t("replicas.count", pods.length)}</span>
  ) : (
    <span className="truncate" translate="no">
      {first}
    </span>
  )
}

function OnlyPod({ pod, onClear }: { pod: string; onClear: () => void }) {
  const t = useT()
  return (
    <span className="flex min-w-0 items-center gap-2 text-sm">
      <span className="shrink-0 text-secondary">{t("events.forPod")}</span>
      <span
        className="inline-flex min-w-0 items-center gap-1 rounded-md border bg-muted/50 py-0.5 pr-1 pl-2.5 type-mono"
        translate="no"
      >
        <span className="truncate">{pod}</span>
        <button
          type="button"
          onClick={onClear}
          aria-label={t("events.clearPod")}
          className="flex size-5 shrink-0 items-center justify-center rounded-md text-secondary hit-area hover:bg-muted hover:text-main"
        >
          <XIcon className="size-3" aria-hidden="true" />
        </button>
      </span>
    </span>
  )
}
