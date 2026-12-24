import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useEffect, useEffectEvent, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { clusterEventsQuery } from "@/api/queries"
import { Ago, Segmented } from "@/components/bits"
import { FilterField } from "@/components/filter-field"
import { UpdatedAt } from "@/components/freshness"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { FoldedRows, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { NotRead } from "@/components/unreachable"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectPlace } from "@/lib/objects"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { eventRows, eventWord, type EventRow } from "@/model/events"
import { severity } from "@/model/severity"
import { Forbidden } from "@/routes/cluster/forbidden"
import { ClusterFrame } from "@/routes/cluster/frame"
import type { ClusterEventsSearch } from "@/routes/search"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const route = getRouteApi("/cluster/events")

type ClusterEvent = Schemas.ClusterEventView

/** Rows drawn before "more" opens the rest. */
const ROWS_SHOWN = 100
const TYPING = 300

export function EventsPage() {
  const t = useT()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const events = useQuery(clusterEventsQuery(search))
  const set = (patch: Partial<ClusterEventsSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
  return (
    <ClusterFrame tab="events">
      <div className="flex flex-col gap-3">
        <Filters search={search} choices={events.data} onChange={set}>
          <Refresh
            at={events.dataUpdatedAt}
            busy={events.isFetching}
            onRefresh={() => void events.refetch()}
          />
        </Filters>
        <Answer
          events={events}
          empty={
            isFiltered(search)
              ? t("clusterEvents.noMatch")
              : search.type === "all"
                ? t("clusterEvents.none")
                : t("events.noWarnings")
          }
          filtered={isFiltered(search)}
          onClear={() => set({ namespace: undefined, kind: undefined, q: undefined })}
        />
      </div>
    </ClusterFrame>
  )
}

const isFiltered = ({ namespace, kind, q }: ClusterEventsSearch) =>
  [namespace, kind, q].some(Boolean)

function Answer({
  events,
  empty,
  filtered,
  onClear,
}: {
  events: UseQueryResult<Schemas.ClusterEventList>
  empty: string
  filtered: boolean
  onClear: () => void
}) {
  const t = useT()
  if (events.isPending) return <LoadingRows label={t("common.loading")} rows={8} />
  if (events.isError) return <NotListed error={events.error} />
  const { items, partial } = events.data
  if (items.length === 0)
    return (
      <NoEvents
        title={partial ? t("clusterEvents.noneRead") : empty}
        filtered={filtered}
        partial={partial}
        onClear={onClear}
      />
    )
  return (
    <div className={cn("@container flex flex-col gap-3", events.isPlaceholderData && "opacity-60")}>
      <Sheet>
        <FoldedRows items={eventRows(items)} limit={ROWS_SHOWN} keyOf={(row) => row.event.id}>
          {(row) => <Row row={row} />}
        </FoldedRows>
      </Sheet>
      <Limits list={events.data} />
    </div>
  )
}

function NotListed({ error }: { error: Error }) {
  const t = useT()
  if (isUnreachable(error)) return <NotRead />
  if (!isStatus(error, 403)) return <Problem error={error} />
  return (
    <Forbidden
      error={error}
      what={t("clusterEvents.what")}
      missing={[{ group: "events.k8s.io", resources: ["events"], verbs: ["list"] }]}
      role="overview"
    />
  )
}

/** What the list does not hold: events past one answer, past one read, and older ones. */
function Limits({ list: { items, totalSize, partial } }: { list: Schemas.ClusterEventList }) {
  const t = useT()
  return (
    <p className="type-meta text-secondary">
      {t("common.sentences", [
        totalSize > items.length ? t("clusterEvents.newest", items.length, totalSize) : undefined,
        partial ? t("clusterEvents.partial") : undefined,
        t("clusterEvents.kept"),
      ])}
    </p>
  )
}

function Row({ row: { event, count, warning } }: { row: EventRow }) {
  const t = useT()
  const times = count > 1 ? t("clusterEvents.times", count) : undefined
  return (
    <RowLink event={event}>
      <span className="flex h-5 items-center">
        <StatusDot health={warning ? severity.warningEvent : "idle"} />
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2">
          <span className="sr-only">{warning ? t("events.warning") : t("events.normal")}</span>
          <What event={event} />
          <Whose event={event} />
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
    </RowLink>
  )
}

/** "redis keeps restarting", or the reason itself when it has no plain words. */
function What({ event }: { event: ClusterEvent }) {
  const t = useT()
  const word = eventWord(event)
  const name = event.service?.name ?? event.regarding?.name ?? ""
  return (
    <span className="min-w-0 text-sm font-medium break-words text-main" title={event.reason}>
      {word ? t(`event.word.${word}`, name) : `${name} ${event.reason}`}
    </span>
  )
}

/** The project of a service, "Server" for a server, and what any other object is. */
function Whose({ event: { service, regarding } }: { event: ClusterEvent }) {
  const t = useT()
  if (!regarding) return null
  const { kind, namespace } = regarding
  return (
    <span className="flex min-w-0 gap-x-2 type-meta text-secondary">
      {namespace ? (
        <span className="truncate" translate="no">
          {namespace}
        </span>
      ) : null}
      {service ? null : (
        <span>{kind === "Node" ? t("clusterEvents.server") : kindName(t, kind)}</span>
      )}
    </span>
  )
}

const rowClass = "flex w-full items-start gap-3 px-5 py-3 text-left type-body"

/** Opens the service, the servers, or the object the event is about. */
function RowLink({ event, children }: { event: ClusterEvent; children: ReactNode }) {
  const { service, regarding } = event
  const className = cn(rowClass, "focus-inset hover:bg-v2-surface-hover")
  const content = (
    <>
      {children}
      <span className="flex h-5 shrink-0 items-center">
        <CaretRightIcon className="size-4 text-secondary" aria-hidden="true" />
      </span>
    </>
  )
  if (service?.namespace)
    return (
      <Link {...serviceLink(service.namespace, service, { tab: "events" })} className={className}>
        {content}
      </Link>
    )
  if (regarding?.kind === "Node")
    return (
      <Link to="/cluster" className={className}>
        {content}
      </Link>
    )
  const place = regarding ? objectPlace(regarding) : undefined
  if (!place) return <div className={rowClass}>{children}</div>
  return (
    <Link
      to="/projects/$project/objects"
      params={{ project: place.project }}
      search={{ object: place.object }}
      className={className}
    >
      {content}
    </Link>
  )
}

/** An empty list is not proof that nothing happened, so it says what it cannot hold: events
 * Kubernetes no longer keeps, and those past the limit of one read. */
function NoEvents({
  title,
  filtered,
  partial,
  onClear,
}: {
  title: string
  filtered: boolean
  partial: boolean
  onClear: () => void
}) {
  const t = useT()
  return (
    <Empty size="sm">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind={filtered ? "no-results" : "empty"} seed="cluster-events" />
        </EmptyMedia>
        <EmptyTitle>{title}</EmptyTitle>
        <EmptyDescription>
          {t("common.sentences", [
            partial ? t("clusterEvents.partial") : undefined,
            t("clusterEvents.kept"),
          ])}
        </EmptyDescription>
      </EmptyHeader>
      {filtered ? (
        <EmptyContent>
          <Button variant="outline" size="sm" onClick={onClear}>
            {t("clusterEvents.clear")}
          </Button>
        </EmptyContent>
      ) : null}
    </Empty>
  )
}

function Filters({
  search,
  choices,
  onChange,
  children,
}: {
  search: ClusterEventsSearch
  choices?: Schemas.ClusterEventList
  onChange: (patch: Partial<ClusterEventsSearch>) => void
  children: ReactNode
}) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center gap-2">
      <div className="max-sm:-order-2">
        <Segmented
          label={t("events.show")}
          value={search.type ?? "warnings"}
          onChange={(value) => onChange({ type: value === "all" ? value : undefined })}
          options={[
            { value: "warnings", label: t("events.warnings") },
            { value: "all", label: t("common.all") },
          ]}
        />
      </div>
      <Whom search={search} choices={choices} onChange={onChange} />
      <TextFilter value={search.q ?? ""} onChange={(q) => onChange({ q: q || undefined })} />
      <span className="ml-auto flex items-center gap-1 type-meta text-secondary max-sm:-order-1">
        {children}
      </span>
    </div>
  )
}

const ANY = ""
/** Not a name a Namespace can have. */
const SERVERS = "/servers"

/** Every project, one of them, or the servers. A chosen one stays when no event has it any more. */
function Whom({
  search: { namespace, kind },
  choices,
  onChange,
}: {
  search: ClusterEventsSearch
  choices?: Schemas.ClusterEventList
  onChange: (patch: Partial<ClusterEventsSearch>) => void
}) {
  const t = useT()
  const read = choices?.namespaces ?? []
  const projects = namespace && !read.includes(namespace) ? [namespace, ...read] : read
  const servers = kind === "Node" || choices?.kinds.includes("Node")
  return (
    <Select
      size="sm"
      value={kind === "Node" ? SERVERS : (namespace ?? ANY)}
      onValueChange={(next) =>
        onChange({
          namespace: next === SERVERS || next === ANY ? undefined : next,
          kind: next === SERVERS ? "Node" : undefined,
        })
      }
      aria-label={t("clusterEvents.project")}
      className="max-w-48"
      items={[
        { value: ANY, label: t("clusterEvents.anyProject") },
        ...projects.map((project) => ({ value: project, label: project })),
        ...(servers ? [{ value: SERVERS, label: t("clusterEvents.servers") }] : []),
      ]}
    />
  )
}

/** Asks the server once typing pauses; Back and a link start it again from the URL. */
function TextFilter({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const t = useT()
  const [typed, setTyped] = useState({ text: value, seen: value, sent: value })
  // What this field sent comes back later in the URL; more may have been typed since.
  if (typed.seen !== value)
    setTyped({ ...typed, text: value === typed.sent ? typed.text : value, seen: value })
  const report = useEffectEvent((sent: string) => {
    setTyped((previous) => ({ ...previous, sent }))
    onChange(sent)
  })
  const text = typed.text.trim()
  useEffect(() => {
    if (text === value) return undefined
    const timer = window.setTimeout(() => report(text), TYPING)
    return () => window.clearTimeout(timer)
  }, [text, value])
  return (
    <FilterField
      value={typed.text}
      onChange={(next) => setTyped({ ...typed, text: next })}
      label={t("clusterEvents.filter")}
      slash
    />
  )
}

function Refresh({ at, busy, onRefresh }: { at: number; busy: boolean; onRefresh: () => void }) {
  const t = useT()
  return (
    <>
      {at ? <UpdatedAt at={at} /> : null}
      <Tooltip content={t("freshness.refresh")}>
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={onRefresh}
          disabled={busy}
          aria-busy={busy}
          aria-label={t("freshness.refresh")}
        >
          <ArrowClockwiseIcon
            aria-hidden="true"
            className={cn(busy && "motion-safe:animate-spin motion-reduce:animate-pulse")}
          />
        </Button>
      </Tooltip>
    </>
  )
}
