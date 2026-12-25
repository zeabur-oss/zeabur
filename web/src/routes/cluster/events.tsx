import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useEffect, useEffectEvent, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import CheckCircleIcon from "~icons/ph/check-circle"
import PulseIcon from "~icons/ph/pulse"

import { isStatus, isUnreachable, type Schemas, isUnread } from "@/api/client"
import { clusterEventsQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { EventFacts, EventFrame, eventRowClass, EventRows } from "@/components/event-frame"
import { FilterField } from "@/components/filter-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { NotRead } from "@/components/unreachable"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectPlace } from "@/lib/objects"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { eventRows, eventWord, type EventRow } from "@/model/events"
import { Forbidden } from "@/routes/cluster/forbidden"
import { ClusterFrame } from "@/routes/cluster/frame"
import type { ClusterEventsSearch } from "@/routes/search"
import { Select } from "@zeabur-oss/design-system/components/select"

const route = getRouteApi("/cluster/events")

type ClusterEvent = Schemas.ClusterEventView

const TYPING = 300

export function EventsPage() {
  const t = useT()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const events = useQuery(clusterEventsQuery(search))
  const set = (patch: Partial<ClusterEventsSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
  if (isUnread(events))
    return (
      <ClusterFrame tab="events">
        <NotListed error={events.error} />
      </ClusterFrame>
    )
  return (
    <ClusterFrame tab="events">
      <EventFrame
        toolbar={<Filters search={search} choices={events.data} onChange={set} />}
        note={events.data ? <Limits list={events.data} /> : undefined}
        busy={events.isFetching}
        onRefresh={() => void events.refetch()}
      >
        {events.data ? (
          <div className={cn("flex flex-col", events.isPlaceholderData && "opacity-60")}>
            <Listed
              list={events.data}
              search={search}
              onClear={() => set({ namespace: undefined, kind: undefined, q: undefined })}
            />
          </div>
        ) : (
          <div className="p-3">
            <LoadingRows label={t("common.loading")} rows={8} />
          </div>
        )}
      </EventFrame>
    </ClusterFrame>
  )
}

/** The rows, or why there is none. An empty list is not proof that nothing happened: `Limits` under
 * it says what it cannot hold. */
function Listed({
  list: { items, partial },
  search,
  onClear,
}: {
  list: Schemas.ClusterEventList
  search: ClusterEventsSearch
  onClear: () => void
}) {
  const t = useT()
  if (items.length > 0)
    return <EventRows rows={eventRows(items)}>{(row) => <Row row={row} />}</EventRows>
  if ([search.namespace, search.kind, search.q].some(Boolean))
    return (
      <NothingFound
        title={t(partial ? "clusterEvents.noneRead" : "clusterEvents.noMatch")}
        query={search.q}
        clear={t("common.clearFilters")}
        onClear={onClear}
        framed
      />
    )
  return search.type === "all" ? (
    <EmptyPage icon={PulseIcon} title={t("events.none")} framed />
  ) : (
    <EmptyPage icon={CheckCircleIcon} title={t("events.noWarnings")} framed />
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
      page
    />
  )
}

/** What the list does not hold: events past one answer, past one read, and older ones. */
function Limits({ list: { items, totalSize, partial } }: { list: Schemas.ClusterEventList }) {
  const t = useT()
  return (
    <>
      {t("common.sentences", [
        totalSize > items.length ? t("clusterEvents.newest", items.length, totalSize) : undefined,
        partial ? t("clusterEvents.partial") : undefined,
        t("clusterEvents.kept"),
      ])}
    </>
  )
}

function Row({ row }: { row: EventRow }) {
  return (
    <RowLink event={row.event}>
      <EventFacts
        row={row}
        title={<What event={row.event} />}
        about={<Whose event={row.event} />}
      />
    </RowLink>
  )
}

/** "redis keeps restarting", or the reason itself when it has no plain words. */
function What({ event }: { event: ClusterEvent }) {
  const t = useT()
  const word = eventWord(event)
  const name = event.service?.name ?? event.regarding?.name ?? ""
  return (
    <span title={event.reason}>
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
    <>
      {namespace ? (
        <span className="truncate" translate="no">
          {namespace}
        </span>
      ) : null}
      {service ? null : (
        <span>{kind === "Node" ? t("clusterEvents.server") : kindName(t, kind)}</span>
      )}
    </>
  )
}

/** Opens the service, the servers, or the object the event is about. */
function RowLink({ event, children }: { event: ClusterEvent; children: ReactNode }) {
  const { service, regarding } = event
  const className = cn(eventRowClass, "focus-inset hover:bg-v2-surface-hover")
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
  if (!place) return <div className={eventRowClass}>{children}</div>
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

function Filters({
  search,
  choices,
  onChange,
}: {
  search: ClusterEventsSearch
  choices?: Schemas.ClusterEventList
  onChange: (patch: Partial<ClusterEventsSearch>) => void
}) {
  const t = useT()
  return (
    <>
      <Segmented
        label={t("events.show")}
        value={search.type ?? "warnings"}
        onChange={(value) => onChange({ type: value === "all" ? value : undefined })}
        options={[
          { value: "warnings", label: t("events.warnings") },
          { value: "all", label: t("common.all") },
        ]}
      />
      <Whom search={search} choices={choices} onChange={onChange} />
      <TextFilter value={search.q ?? ""} onChange={(q) => onChange({ q: q || undefined })} />
    </>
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
