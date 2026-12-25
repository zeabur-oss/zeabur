// The project's facts beside its services: domains, object storage, backups and what happened
// lately.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowRightIcon from "~icons/ph/arrow-right"
import CaretRightIcon from "~icons/ph/caret-right"
import GlobeIcon from "~icons/ph/globe"
import LockSimpleIcon from "~icons/ph/lock-simple"
import LockSimpleOpenIcon from "~icons/ph/lock-simple-open"

import type { Schemas } from "@/api/client"
import { projectAlertsQuery, projectTimelineQuery } from "@/api/queries"
import { AlertList, AlertsRefused, RecentNote } from "@/components/alerts"
import { Ago } from "@/components/bits"
import { refusedAmong, RefusedKinds, Unusable } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import {
  CoverageRow,
  failingCoverage,
  ProviderNotes,
  shownCoverage,
  useBackups,
} from "@/components/backups"
import {
  NewObjectStorageButton,
  ObjectStorageNotes,
  ObjectStorageRow,
  useObjectStorage,
} from "@/components/object-storage"
import { useSentence, useT, type Translate } from "@/i18n"
import { isRefused, reasonOf } from "@/lib/status"
import { podEventsLink, serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import {
  serviceTitle,
  healthRank,
  hostUrl,
  isWarning,
  statusOf,
  projectDomains,
  type Domain,
  type Health,
  type Event,
  type Project,
  type Service,
} from "@/model/service"
import { folded, serviceOf, type Alert } from "@/model/alerts"
import { activityTone, warningTone } from "@/model/severity"
import { refusedPlaces } from "@/routes/project/data"
import { FilterBox } from "@/routes/project/filter-box"

function Heading({
  id,
  title,
  count,
  children,
  className,
}: {
  id: string
  title: ReactNode
  count?: ReactNode
  children?: ReactNode
  className?: string
}) {
  return (
    <div className={cn("flex flex-wrap items-center gap-x-2.5 gap-y-2", className)}>
      <h2 id={id} className="type-heading">
        {title}
      </h2>
      {count !== undefined ? (
        <span className="type-meta text-muted-foreground">{count}</span>
      ) : null}
      {children ? <div className="ml-auto flex items-center">{children}</div> : null}
    </div>
  )
}

const ACTIVITY_SHOWN = 12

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
 * loads, or where it cannot be read, the events that are not warnings stand in. `framed` holds the
 * list in a frame of its own height.
 */
export function Activity({
  project,
  services,
  events,
  unreadable,
  framed = false,
}: {
  project: string
  services: Service[]
  events: Event[]
  unreadable: Schemas.Status[]
  framed?: boolean
}) {
  const t = useT()
  const timeline = useQuery(projectTimelineQuery(project))
  const items = timeline.data?.items
  const limit = framed ? undefined : ACTIVITY_SHOWN
  const list = items ? (
    <TimelineEntries
      project={project}
      services={services}
      entries={items.filter((entry) => !isTrouble(entry)).slice(0, limit)}
      empty={t("timeline.empty")}
    />
  ) : (
    <EventEntries
      project={project}
      services={services}
      events={events.filter((event) => !isWarning(event)).slice(0, limit)}
      empty={t("events.empty")}
    />
  )
  return (
    <section aria-labelledby="project-activity" className="flex flex-col gap-3">
      <Heading id="project-activity" title={t("project.activity")} />
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.events)} line />
      {framed ? (
        <div className="max-h-120 overflow-y-auto rounded-xl border border-v2-border bg-card px-4 py-3">
          {list}
        </div>
      ) : (
        list
      )}
    </section>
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
            {...serviceLink(project, domain.service, { tab: "networking" })}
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
function Domains({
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

/** The project's object storage, when there is some or the operator is installed to make it. */
export function ObjectStorageSection({
  project,
  bare = false,
}: {
  project: string
  bare?: boolean
}) {
  const t = useT()
  const data = useObjectStorage(project).data
  if (!data) return null
  if (data.items.length === 0 && data.error && !isRefused(data.error)) return null
  return (
    <StoreSection
      bare={bare}
      id="project-object-storage"
      title={t("s3.title")}
      count={data.items.length}
      button={(size) => <NewObjectStorageButton project={project} data={data} size={size} />}
    >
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
    </StoreSection>
  )
}

/** A side section of what operators run; `bare` in a drawer, which has the title. */
function StoreSection({
  bare,
  id,
  title,
  count,
  button,
  children,
}: {
  bare: boolean
  id: string
  title: string
  count: number
  button: (size: "xs" | "sm") => ReactNode
  children: ReactNode
}) {
  if (bare)
    return (
      <div className="flex flex-col gap-1">
        <div className="flex">{button("sm")}</div>
        {children}
      </div>
    )
  return (
    <section aria-labelledby={id} className="flex flex-col gap-1">
      <Heading id={id} title={title} count={count || undefined}>
        {button("xs")}
      </Heading>
      {children}
    </section>
  )
}

/** Each volume, database and the namespace with its backups: the Backups drawer. */
function Backups({ project }: { project: string }) {
  const t = useT()
  const data = useBackups(project).data
  if (!data) return null
  const targets = data.coverage.filter((c) => c.target.kind !== "namespace")
  const missing = targets.filter((c) => c.scheduledBy.length === 0 && c.errors.length === 0).length
  return (
    <div className="flex flex-col gap-1">
      {missing > 1 ? (
        <p className="flex items-center gap-2 py-1.5 text-sm">
          <StatusDot health="warn" />
          {t("backups.unbacked", missing, targets.length)}
        </p>
      ) : null}
      <ul className="flex flex-col">
        {shownCoverage(data.coverage).map((c) => (
          <CoverageRow key={`${c.target.kind}/${c.target.name}`} coverage={c} />
        ))}
      </ul>
      <ProviderNotes data={data} />
    </div>
  )
}

/** What Falco saw in the project's containers, when there is something to say. */
function useProjectAlerts(project: string) {
  const data = useQuery(projectAlertsQuery(project)).data
  const said = isRefused(data?.error) || (!data?.error && (data?.items.length ?? 0) > 0)
  return said ? data : undefined
}

/** Every runtime alert, newest first: the Runtime alerts drawer. */
function Alerts({ project, services }: { project: string; services: Service[] }) {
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

type Part = "alerts" | "domains" | "objectStorage" | "backups"

interface Line {
  part: Part
  title: string
  /** The count or fraction beside the title. */
  count: ReactNode
  /** What it comes to, when there is more to say than the count. */
  detail?: string
  /** A dot when something is wrong: failing backups, domains without HTTPS. */
  health?: Health
}

/** The backups line: how many targets are scheduled, and those failing or without a schedule. */
function useBackupLine(project: string, t: Translate): Line | undefined {
  const data = useBackups(project).data
  if (!data) return undefined
  const targets = data.coverage.filter((c) => c.target.kind !== "namespace")
  const failing = failingCoverage(data.coverage).length
  if (targets.length === 0 && failing === 0) return undefined
  const scheduled = targets.filter((c) => c.scheduledBy.length > 0).length
  const missing = targets.filter((c) => c.scheduledBy.length === 0 && c.errors.length === 0).length
  return {
    part: "backups",
    title: t("backups.title"),
    count: targets.length > 0 ? t("backups.scheduledOf", scheduled, targets.length) : null,
    ...(failing > 0
      ? { detail: t("backups.failingCount", failing), health: "fail" as const }
      : missing > 0
        ? { detail: t("backups.unbacked", missing, targets.length), health: "warn" as const }
        : {}),
  }
}

const alertsLine = (t: Translate, alerts: Schemas.RuntimeAlerts): Line => ({
  part: "alerts",
  title: t("alerts.title"),
  count: isRefused(alerts.error) ? "—" : folded(alerts.items).length,
  ...(alerts.items.length > 0 ? { health: "warn" as const } : {}),
})

function domainsLine(t: Translate, domains: Domain[]): Line {
  const insecure = domains.filter((d) => d.https === false).length
  return {
    part: "domains",
    title: t("common.domains"),
    count: domains.length,
    ...(insecure > 0
      ? { detail: t("domains.withoutHttps", insecure), health: "warn" as const }
      : {}),
  }
}

/** Whether a route was listed but could not be read whole: its domains may be missing. */
const hasUnreadRoutes = (data: Project) => data.routes.some((r) => (r.errors?.length ?? 0) > 0)

const storesLine = (
  t: Translate,
  stores: { items: readonly unknown[]; error?: Schemas.Status | null } | undefined,
): Line[] =>
  stores && (stores.items.length > 0 || isRefused(stores.error))
    ? [{ part: "objectStorage", title: t("s3.title"), count: stores.items.length }]
    : []

/** The lines of the resource summary, in order, each only when its part has something or
 * Zeabur could not read it. */
function useResourceLines(project: string, data: Project, refusedRoutes: boolean): Line[] {
  const t = useT()
  const alerts = useProjectAlerts(project)
  const stores = useObjectStorage(project).data
  const domains = projectDomains(data)
  const backups = useBackupLine(project, t)
  const routesShown = domains.length > 0 || refusedRoutes || hasUnreadRoutes(data)
  return [
    ...(alerts ? [alertsLine(t, alerts)] : []),
    ...(routesShown ? [domainsLine(t, domains)] : []),
    ...storesLine(t, stores),
    ...(backups ? [backups] : []),
  ]
}

function ResourceButton({ line, onOpen }: { line: Line; onOpen: () => void }) {
  return (
    <button
      type="button"
      className="flex w-full items-center gap-2.5 py-2.75 text-left hover:text-foreground"
      onClick={onOpen}
    >
      <div className="flex min-w-0 flex-1 flex-col">
        <span className="flex items-baseline gap-2">
          <span className="font-medium">{line.title}</span>
          <span className="type-meta text-muted-foreground tabular-nums">{line.count}</span>
        </span>
        {line.detail ? (
          <span className="flex items-center gap-1.5 type-meta text-muted-foreground">
            {line.health ? <StatusDot health={line.health} className="size-1.5" /> : null}
            <span className="truncate">{line.detail}</span>
          </span>
        ) : null}
      </div>
      {line.health && !line.detail ? <StatusDot health={line.health} /> : null}
      <CaretRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-tertiary" />
    </button>
  )
}

/**
 * The project's resources as one summary: runtime alerts, domains, object storage and
 * backups, a line each with its count and what is wrong, opening the whole list in a drawer.
 * Problems themselves are in Needs attention; a line only marks that its part has one.
 */
export function Resources({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  const t = useT()
  const [open, setOpen] = useState<Part>()
  const refused = (resources: readonly string[]) => refusedAmong(unreadable, resources)
  const lines = useResourceLines(project, data, refused(refusedPlaces.routes).length > 0)
  if (lines.length === 0) return null
  const bodies: Record<Part, () => ReactNode> = {
    alerts: () => <Alerts project={project} services={data.services} />,
    domains: () => (
      <Domains project={project} data={data} refused={refused(refusedPlaces.routes)} />
    ),
    objectStorage: () => <ObjectStorageSection project={project} bare />,
    backups: () => <Backups project={project} />,
  }
  const titles = Object.fromEntries(lines.map((line) => [line.part, line.title]))
  return (
    <section aria-labelledby="project-resources" className="flex flex-col gap-1">
      <Heading id="project-resources" title={t("project.resources")} />
      <ul className="flex flex-col">
        {lines.map((line) => (
          <li key={line.part} className="border-t border-rule first:border-t-0">
            <ResourceButton line={line} onOpen={() => setOpen(line.part)} />
          </li>
        ))}
      </ul>
      <Drawer
        open={open !== undefined}
        onOpenChange={(next) => {
          if (!next) setOpen(undefined)
        }}
        title={open ? titles[open] : undefined}
        closeLabel={t("common.close")}
        size="xl"
      >
        {open ? bodies[open]() : null}
      </Drawer>
    </section>
  )
}
