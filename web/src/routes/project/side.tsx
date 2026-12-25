// What the project's menu opens: activity, domains and runtime alerts; and its object storage.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import ArrowRightIcon from "~icons/ph/arrow-right"
import GlobeIcon from "~icons/ph/globe"
import LockSimpleIcon from "~icons/ph/lock-simple"
import LockSimpleOpenIcon from "~icons/ph/lock-simple-open"

import type { Schemas } from "@/api/client"
import { projectAlertsQuery, projectTimelineQuery } from "@/api/queries"
import { AlertList, AlertsRefused, RecentNote } from "@/components/alerts"
import { Ago } from "@/components/bits"
import { refusedAmong, RefusedKinds, Unusable } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import {
  NewObjectStorageButton,
  ObjectStorageNotes,
  ObjectStorageRow,
  useObjectStorage,
} from "@/components/object-storage"
import { useSentence, useT, type Translate } from "@/i18n"
import { isRefused, reasonOf } from "@/lib/status"
import { podEventsLink, serviceLink } from "@/lib/place"
import {
  serviceTitle,
  healthRank,
  hostUrl,
  isWarning,
  statusOf,
  projectDomains,
  type Domain,
  type Event,
  type Project,
  type Service,
} from "@/model/service"
import { serviceOf, type Alert } from "@/model/alerts"
import { activityTone, warningTone } from "@/model/severity"
import { refusedPlaces } from "@/routes/project/data"
import { FilterBox } from "@/routes/project/filter-box"

type Entry = Schemas.TimelineEntry

/** Who wrote it: the tool by name, or the field manager when no tool is known. */
export const writerOf = (t: Translate, writer: Entry["writer"]) =>
  writer
    ? writer.tool === "other" || writer.tool === "controller"
      ? writer.manager
      : t(`timeline.tool.${writer.tool}`)
    : undefined

/** Warnings and crashes: a service's status and Needs attention already say them. */
const isTrouble = (entry: Entry) => entry.kind === "warning" || entry.kind === "termination"

/**
 * What changed in the project, newest first: releases, writes and who made them. Warnings and
 * crashes are left out; Needs attention and each service's status carry them. Before the timeline
 * loads, or where it cannot be read, the events that are not warnings stand in.
 */
export function Activity({
  project,
  services,
  events,
  unreadable,
}: {
  project: string
  services: Service[]
  events: Event[]
  unreadable: Schemas.Status[]
}) {
  const t = useT()
  const items = useQuery(projectTimelineQuery(project)).data?.items
  return (
    <div className="flex flex-col gap-3">
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.events)} line />
      {items ? (
        <TimelineEntries
          project={project}
          services={services}
          entries={items.filter((entry) => !isTrouble(entry))}
          empty={t("timeline.empty")}
        />
      ) : (
        <EventEntries
          project={project}
          services={services}
          events={events.filter((event) => !isWarning(event))}
          empty={t("events.empty")}
        />
      )}
    </div>
  )
}

/** Whether a sentence already names the workload, so its line under it need not. */
const names = (entry: Entry) =>
  Object.values(entry.message.params ?? {}).some(
    (value) => typeof value === "string" && value.includes(entry.workload.name),
  )

/** Timeline entries as a list. */
function TimelineEntries({
  project,
  services,
  entries,
  empty,
}: {
  project: string
  services: Service[]
  entries: Entry[]
  empty: string
}) {
  if (entries.length === 0)
    return (
      <p className="flex items-center gap-2 text-sm text-muted-foreground">
        <StatusDot health="ok" />
        {empty}
      </p>
    )
  return (
    <Timeline>
      {entries.map((entry, i) => (
        <TimelineRow
          key={`${entry.at}/${entry.kind}/${entry.workload.name}/${i}`}
          project={project}
          services={services}
          entry={entry}
        />
      ))}
    </Timeline>
  )
}

/** The replica a change names: a link to its events while the workload still runs it. */
function ReplicaName({
  project,
  service,
  name,
}: {
  project: string
  service?: Service
  name: string
}) {
  const replica = service?.pods.find((p) => p.name === name)
  if (!service || !replica) return <span translate="no">{name}</span>
  return (
    <Link
      {...podEventsLink(project, service, replica.name)}
      className="hover:text-foreground hover:underline"
      translate="no"
    >
      {replica.name}
    </Link>
  )
}

/** The line under a change: the workload unless the sentence names it, the replica, and who. */
function RowMeta({
  project,
  service,
  entry,
  who,
}: {
  project: string
  service?: Service
  entry: Entry
  who?: string
}) {
  const t = useT()
  const replica = entry.message.params?.replica
  return (
    <span className="flex flex-wrap items-center gap-x-1.5">
      {names(entry) ? null : service ? (
        <Link
          {...serviceLink(project, service)}
          className="hover:text-foreground hover:underline"
          translate="no"
        >
          {entry.workload.name}
        </Link>
      ) : (
        <span translate="no">{entry.workload.name}</span>
      )}
      {replica ? (
        <span>
          {t("events.forPod")} <ReplicaName project={project} service={service} name={replica} />
        </span>
      ) : null}
      {who ? <span>{t("timeline.by", who)}</span> : null}
    </span>
  )
}

/** How many times a change repeated, when its sentence does not already say. */
const timesOf = (entry: Entry) =>
  (entry.count ?? 0) > 1 && entry.message.params?.count === undefined ? entry.count : undefined

/** A warning's note from the cluster, shown under its sentence. */
const warningNote = (entry: Entry) =>
  entry.kind === "warning" ? entry.message.params?.note : undefined

/** One change in the timeline: its sentence, the workload and replica it names, and who made it. */
function TimelineRow({
  project,
  services,
  entry,
}: {
  project: string
  services: Service[]
  entry: Entry
}) {
  const t = useT()
  const write = useSentence()
  const service = services.find(
    (s) => s.kind === entry.workload.kind && s.name === entry.workload.name,
  )
  const who = writerOf(t, entry.writer)
  const note = warningNote(entry)
  return (
    <TimelineItem
      tone={activityTone(entry, service && statusOf(service).health)}
      time={<Ago iso={entry.at} />}
      title={
        <span className="wrap-anywhere">
          {write(entry.message)}
          {timesOf(entry) ? <span className="text-muted-foreground"> ×{entry.count}</span> : null}
        </span>
      }
      meta={
        names(entry) && !who && !entry.message.params?.replica ? undefined : (
          <RowMeta project={project} service={service} entry={entry} who={who} />
        )
      }
    >
      {note ? (
        <p className="type-meta break-words text-muted-foreground" translate="no">
          {note}
        </p>
      ) : undefined}
    </TimelineItem>
  )
}

function EventEntries({
  project,
  services,
  events,
  empty,
}: {
  project: string
  services: Service[]
  events: Event[]
  empty: string
}) {
  const t = useT()
  const serviceOf = (event: Event) => {
    const regarding = event.regarding
    if (!regarding) return undefined
    return services.find((s) =>
      regarding.kind === "Pod"
        ? s.pods.some((p) => p.name === regarding.name)
        : s.kind === regarding.kind && s.name === regarding.name,
    )
  }
  const objectLink = (event: Event, service: Service | undefined) => {
    const regarding = event.regarding
    if (!regarding) return null
    if (!service)
      return <span translate="no">{`${regarding.kind.toLowerCase()}/${regarding.name}`}</span>
    const link = (
      <Link
        {...serviceLink(project, service, { tab: "events" })}
        className="hover:text-foreground hover:underline"
        translate="no"
      >
        {serviceTitle(service)}
      </Link>
    )
    if (regarding.kind !== "Pod") return link
    return (
      <span className="flex flex-wrap items-center gap-x-1.5">
        {link}
        <span>
          {t("events.forPod")}{" "}
          <Link
            {...podEventsLink(project, service, regarding.name)}
            className="hover:text-foreground hover:underline"
            translate="no"
          >
            {regarding.name}
          </Link>
        </span>
      </span>
    )
  }
  if (events.length === 0)
    return (
      <p className="flex items-center gap-2 text-sm text-muted-foreground">
        <StatusDot health="ok" />
        {empty}
      </p>
    )
  return (
    <Timeline>
      {events.map((event) => {
        const service = serviceOf(event)
        return (
          <TimelineItem
            key={event.id}
            tone={
              isWarning(event)
                ? warningTone(event.warning, service && statusOf(service).health)
                : "idle"
            }
            time={event.lastSeenAt ? <Ago iso={event.lastSeenAt} /> : undefined}
            title={
              <span>
                <span className="font-medium" translate="no">
                  {event.reason}
                </span>
                {event.count > 1 ? (
                  <span className="text-muted-foreground"> ×{event.count}</span>
                ) : null}
              </span>
            }
            meta={objectLink(event, service)}
          >
            {event.note ? (
              <span className="line-clamp-2 text-muted-foreground">{event.note}</span>
            ) : undefined}
          </TimelineItem>
        )
      })}
    </Timeline>
  )
}

const sideRow = "flex items-center gap-2.5 border-t border-rule py-2.75"

const domainRank = (d: Domain) =>
  (d.https === false ? 0 : 10) + healthRank[statusOf(d.service).health]

/** Domains without HTTPS, then those of failing services, then the rest by host. */
const byException = (domains: Domain[]) =>
  domains.toSorted((a, b) => domainRank(a) - domainRank(b) || a.host.localeCompare(b.host))

function DomainRow({ project, domain }: { project: string; domain: Domain }) {
  const t = useT()
  const Lock =
    domain.https === undefined ? GlobeIcon : domain.https ? LockSimpleIcon : LockSimpleOpenIcon
  return (
    <li className={sideRow}>
      <Tooltip
        content={
          domain.https === undefined
            ? t("domains.gatewayHttps")
            : domain.https
              ? t("domains.https")
              : "HTTP"
        }
      >
        <Lock aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
      </Tooltip>
      <div className="flex min-w-0 flex-1 flex-col">
        {domain.https ? <span className="sr-only">{t("domains.https")}</span> : null}
        <a
          href={hostUrl(domain)}
          target="_blank"
          rel="noreferrer noopener"
          className="truncate type-mono hover:underline"
          translate="no"
        >
          {domain.host}
          <span className="sr-only"> {t("common.newTab")}</span>
        </a>
        <span className="flex min-w-0 items-center gap-1.5 type-meta text-muted-foreground">
          <ArrowRightIcon className="size-3 shrink-0" aria-hidden="true" />
          <Link
            {...serviceLink(project, domain.service, { tab: "networking", domain: domain.host })}
            className="truncate hover:text-foreground hover:underline"
            translate="no"
          >
            {serviceTitle(domain.service)}
          </Link>
        </span>
      </div>
    </li>
  )
}

/** Every domain, filtered by host or service. */
function DomainList({
  project,
  domains,
  needle = "",
}: {
  project: string
  domains: Domain[]
  needle?: string
}) {
  const t = useT()
  const rows = domains.filter(
    (d) =>
      !needle ||
      `${d.host} ${d.service.name} ${serviceTitle(d.service)}`.toLowerCase().includes(needle),
  )
  if (rows.length === 0)
    return <p className="type-meta text-muted-foreground">{t("domains.noMatch")}</p>
  return (
    <ul className="flex flex-col">
      {rows.map((domain) => (
        <DomainRow key={domain.host} project={project} domain={domain} />
      ))}
    </ul>
  )
}

/** A route that does not read stays in the list; its fields that do not read, and why. */
function UnreadRoutes({ routes }: { routes: Schemas.Route[] }) {
  const t = useT()
  return routes.map((route) => (
    <p
      key={route.name}
      className="type-meta text-muted-foreground"
      title={(route.errors ?? []).map(reasonOf).join("\n")}
    >
      {t(
        "domains.unreadable",
        route.name,
        (route.errors ?? [])
          .flatMap((e) => e.details?.causes?.map((c) => c.field ?? "") ?? [])
          .join(", "),
      )}
    </p>
  ))
}

/** Every domain, with a filter: the Domains drawer. */
export function Domains({
  project,
  data,
  refused,
}: {
  project: string
  data: Project
  refused: Schemas.Status[]
}) {
  const t = useT()
  const [query, setQuery] = useState("")
  const domains = byException(projectDomains(data))
  const unread = data.routes.filter((r) => (r.errors?.length ?? 0) > 0)
  return (
    <div className="flex flex-col gap-3">
      <RefusedKinds errors={refused} line />
      <UnreadRoutes routes={unread} />
      <FilterBox value={query} onChange={setQuery} label={t("domains.filter")} />
      <DomainList project={project} domains={domains} needle={query.trim().toLowerCase()} />
    </div>
  )
}

/** The object storage of a project with no service yet. */
export function ObjectStorageSection({ project }: { project: string }) {
  const t = useT()
  const data = useObjectStorage(project).data
  if (!data) return null
  if (data.items.length === 0 && data.error && !isRefused(data.error)) return null
  return (
    <section aria-labelledby="project-object-storage" className="flex flex-col gap-1">
      <SectionHeader
        id="project-object-storage"
        title={t("s3.title")}
        count={data.items.length || undefined}
        action={<NewObjectStorageButton project={project} data={data} />}
      />
      {data.items.length === 0 && !data.error ? (
        <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
          {t("s3.empty")}
        </p>
      ) : (
        <ul className="flex flex-col">
          {data.items.map((store) => (
            <ObjectStorageRow key={store.name} project={project} store={store} />
          ))}
        </ul>
      )}
      <ObjectStorageNotes data={data} />
    </section>
  )
}

/** What Falco saw in the project's containers, when there is something to say. */
export function useProjectAlerts(project: string) {
  const data = useQuery(projectAlertsQuery(project)).data
  const said = isRefused(data?.error) || (!data?.error && (data?.items.length ?? 0) > 0)
  return said ? data : undefined
}

/** Every runtime alert, newest first: the Runtime alerts drawer. */
export function Alerts({ project, services }: { project: string; services: Service[] }) {
  const data = useProjectAlerts(project)
  if (!data) return null
  const place = (alert: Alert) => {
    const service = serviceOf(alert, services)
    if (!service) return null
    return (
      <Link
        {...serviceLink(project, service)}
        className="truncate font-medium text-foreground hover:underline"
        translate="no"
      >
        {serviceTitle(service)}
      </Link>
    )
  }
  return (
    <div className="flex flex-col gap-3">
      <AlertsRefused data={data} />
      <Unusable errors={data.errors} />
      <RecentNote />
      <AlertList alerts={data.items} place={place} />
    </div>
  )
}

/** Whether there is something to show under Domains: a domain, or a route that did not read. */
export const hasDomains = (data: Project, refused: Schemas.Status[]) =>
  refused.length > 0 ||
  projectDomains(data).length > 0 ||
  data.routes.some((r) => (r.errors?.length ?? 0) > 0)
