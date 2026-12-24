import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useEffect, useEffectEvent, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { clusterEventsQuery } from "@/api/queries"
import { Ago, Segmented } from "@/components/bits"
import { FilterField } from "@/components/filter-field"
import { UpdatedAt } from "@/components/freshness"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ColumnNames, FoldedRows, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { NotRead } from "@/components/unreachable"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { eventWord } from "@/model/overview"
import { isWarning } from "@/model/service"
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
          onClear={() =>
            set({ namespace: undefined, kind: undefined, reason: undefined, q: undefined })
          }
        />
      </div>
    </ClusterFrame>
  )
}

const isFiltered = ({ namespace, kind, reason, q }: ClusterEventsSearch) =>
  [namespace, kind, reason, q].some(Boolean)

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
  if (events.isError) {
    if (isUnreachable(events.error)) return <NotRead />
    if (!isStatus(events.error, 403)) return <Problem error={events.error} />
    return (
      <Forbidden
        error={events.error}
        what={t("clusterEvents.what")}
        missing={[{ group: "events.k8s.io", resources: ["events"], verbs: ["list"] }]}
        role="overview"
      />
    )
  }
  const { items, totalSize, partial } = events.data
  if (items.length === 0)
    return <NoEvents title={empty} filtered={filtered} partial={partial} onClear={onClear} />
  return (
    <div className={cn("@container flex flex-col gap-3", events.isPlaceholderData && "opacity-60")}>
      <Sheet>
        <ColumnNames className="hidden @3xl:grid @3xl:grid-cols-cluster-event">
          <span className="col-start-2">{t("clusterEvents.reason")}</span>
          <span>{t("clusterEvents.object")}</span>
          <span className="text-right">{t("clusterEvents.count")}</span>
          <span className="text-right">{t("clusterEvents.time")}</span>
        </ColumnNames>
        <FoldedRows items={items} limit={ROWS_SHOWN} keyOf={(event) => event.id}>
          {(event) => <EventRow event={event} />}
        </FoldedRows>
      </Sheet>
      <p className="type-meta text-secondary">
        {t("common.sentences", [
          totalSize > items.length
            ? t("clusterEvents.newest", items.length, totalSize)
            : t("clusterEvents.total", totalSize),
          partial ? t("clusterEvents.partial") : undefined,
          t("clusterEvents.kept"),
        ])}
      </p>
    </div>
  )
}

function EventRow({ event }: { event: ClusterEvent }) {
  const t = useT()
  const warning = isWarning(event)
  const word = eventWord(event.reason)
  return (
    <div className="grid grid-cols-cluster-event-phone gap-x-3 gap-y-1 px-5 py-3 type-body @3xl:grid-cols-cluster-event @3xl:gap-x-6">
      <span className="flex h-5 items-center">
        <StatusDot health={warning ? severity.warningEvent : "idle"} />
      </span>
      <div className="flex min-w-0 flex-col gap-0.5">
        <p className="flex flex-wrap items-baseline gap-x-2 text-sm font-medium text-main">
          <span className="sr-only">{warning ? t("events.warning") : t("events.normal")}</span>
          {word ? t(`event.word.${word}`) : null}
          <span
            className={word ? "type-meta font-normal text-secondary" : undefined}
            translate="no"
          >
            {event.reason}
          </span>
        </p>
        <p className="break-words text-secondary" translate="no">
          {event.note}
        </p>
      </div>
      <EventObject event={event} />
      <span className="text-right type-meta leading-5 text-secondary tabular-nums @max-3xl:hidden">
        {event.count}
      </span>
      <span className="text-right type-meta leading-5 text-secondary tabular-nums @max-3xl:col-start-3 @max-3xl:row-start-1">
        <Ago iso={event.lastSeenAt} />
        {event.count > 1 ? <span className="block @3xl:hidden">×{event.count}</span> : null}
      </span>
    </div>
  )
}

/** The service the event is about, or the object; then its namespace and what it is. */
function EventObject({ event }: { event: ClusterEvent }) {
  const t = useT()
  const { regarding, service } = event
  if (!regarding) return <span className="@max-3xl:hidden" />
  const namespace = regarding.namespace
  const kind = kindName(t, regarding.kind)
  const name = service?.name ?? regarding.name
  const place =
    service?.namespace && serviceLink(service.namespace, service, { tab: "events" as const })
  return (
    <div className="flex min-w-0 flex-col gap-0.5 @max-3xl:col-span-2 @max-3xl:col-start-2">
      <span className="flex min-w-0 text-main" title={name} translate="no">
        {place ? (
          <Link {...place} className="truncate hover:underline">
            {name}
          </Link>
        ) : (
          <span className="truncate">{name}</span>
        )}
      </span>
      <span className="flex min-w-0 items-baseline gap-x-2 type-meta text-secondary">
        {namespace ? (
          <Link
            to="/projects/$project"
            params={{ project: namespace }}
            className="max-w-1/2 shrink-0 truncate hover:text-main hover:underline"
            title={namespace}
            translate="no"
          >
            {namespace}
          </Link>
        ) : null}
        <span className="truncate" title={regarding.name}>
          {name === regarding.name ? kind : `${kind} ${regarding.name}`}
        </span>
      </span>
    </div>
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

const ANY = ""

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
      <div className="flex w-full gap-2 sm:w-auto">
        <Choice
          label={t("clusterEvents.anyNamespace")}
          value={search.namespace}
          values={choices?.namespaces}
          onChange={(namespace) => onChange({ namespace })}
        />
        <Choice
          label={t("clusterEvents.anyKind")}
          value={search.kind}
          values={choices?.kinds}
          name={(kind) => kindName(t, kind)}
          onChange={(kind) => onChange({ kind })}
        />
        <Choice
          label={t("clusterEvents.anyReason")}
          value={search.reason}
          values={choices?.reasons}
          name={(reason) => {
            const word = eventWord(reason)
            return word ? `${t(`event.word.${word}`)} ${reason}` : reason
          }}
          onChange={(reason) => onChange({ reason })}
        />
      </div>
      <TextFilter value={search.q ?? ""} onChange={(q) => onChange({ q: q || undefined })} />
      <span className="ml-auto flex items-center gap-1 type-meta text-secondary max-sm:-order-1">
        {children}
      </span>
    </div>
  )
}

/** One filter's menu. The chosen value stays in it when no event has it any more. */
function Choice({
  label,
  value,
  values = [],
  name = (it) => it,
  onChange,
}: {
  label: string
  value?: string
  values?: readonly string[]
  name?: (value: string) => string
  onChange: (value?: string) => void
}) {
  const listed = value && !values.includes(value) ? [value, ...values] : values
  return (
    <Select
      size="sm"
      value={value ?? ANY}
      onValueChange={(next) => onChange(next || undefined)}
      aria-label={label}
      className="grow sm:max-w-48 sm:grow-0"
      items={[{ value: ANY, label }, ...listed.map((item) => ({ value: item, label: name(item) }))]}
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
