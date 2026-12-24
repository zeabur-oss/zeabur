// The project's facts beside its services: domains, storage, databases, backups and what happened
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
import {
  projectAlertsQuery,
  projectGapsQuery,
  projectQuery,
  projectTimelineQuery,
} from "@/api/queries"
import { AlertList, AlertsRefused, RecentNote } from "@/components/alerts"
import { Ago } from "@/components/bits"
import { GapList } from "@/components/gaps"
import {
  errorsAmong,
  refusedAmong,
  RefusedKinds,
  UnreadKinds,
  Unusable,
} from "@/components/refused"
import { StatusDot, StatusPill } from "@/components/status"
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
import { useDatabases } from "@/components/databases"
import { isUnused, storageRows, storageTotals, type StorageRow } from "@/model/database-parts"
import { engineName } from "@/model/databases"
import { useSentence, useT, type Translate } from "@/i18n"
import { isRefused, mergeErrors, reasonOf } from "@/lib/status"
import { databaseLink, podEventsLink, serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import {
  serviceTitle,
  claimsOf,
  healthRank,
  hostUrl,
  isWarning,
  serviceId,
  statusOf,
  projectDomains,
  type Domain,
  type Health,
  type Event,
  type Project,
  type Service,
} from "@/model/service"
import { folded, serviceOf, type Alert } from "@/model/alerts"
import { isTrouble, unreadOf } from "@/model/project-summary"
import { activityTone, warningTone } from "@/model/severity"
import { refusedPlaces, workloadKinds } from "@/routes/project/data"
import { FilterBox } from "@/routes/project/filter-box"
import { MeterStack, meterPartTone } from "@zeabur-oss/design-system/components/meter"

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

/**
 * What changed in the project, newest first: releases, writes and who made them. Warnings and
 * crashes are left out; Needs attention and each service's status carry them. Before the timeline
 * loads, or where it cannot be read, the events that are not warnings stand in. `framed` holds the
 * list in a frame of its own height; `bare` is for a drawer, which has the title.
 */
export function Activity({
  project,
  services,
  events,
  unreadable,
  framed = false,
  bare = false,
}: {
  project: string
  services: Service[]
  events: Event[]
  unreadable: Schemas.Status[]
  framed?: boolean
  bare?: boolean
}) {
  const t = useT()
  const timeline = useQuery(projectTimelineQuery(project))
  const items = timeline.data?.items
  const limit = framed || bare ? undefined : ACTIVITY_SHOWN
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
  if (bare)
    return (
      <div className="flex flex-col gap-3">
        <UnreadKinds
          errors={mergeErrors(
            timeline.data?.errors ?? [],
            refusedAmong(unreadable, refusedPlaces.events),
          )}
        />
        {list}
      </div>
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
  unread,
}: {
  project: string
  data: Project
  unread: Schemas.Status[]
}) {
  const t = useT()
  const [query, setQuery] = useState("")
  const domains = byException(projectDomains(data))
  const unreadRoutes = data.routes.filter((r) => (r.errors?.length ?? 0) > 0)
  return (
    <div className="flex flex-col gap-3">
      <UnreadKinds errors={unread} />
      <UnreadRoutes routes={unreadRoutes} />
      <FilterBox value={query} onChange={setQuery} label={t("domains.filter")} />
      <DomainList project={project} domains={domains} needle={query.trim().toLowerCase()} />
    </div>
  )
}

/** The largest volumes get a colour each; the rest share the last, as "Other volumes". */
const METER_PARTS = 3

interface Sized {
  row: StorageRow
  bytes?: number
  /** Its part of the meter. */
  part: number
}

function useVolumes(project: string, data: Project) {
  const databases = useDatabases(project).data?.items ?? []
  // Claims from the whole project, so a database's volumes keep the size its workload mounts.
  const whole = useQuery(projectQuery(project)).data ?? data
  const rows = storageRows(claimsOf(whole), databases, whole.owners ?? [])
  const largest = rows
    .filter((r) => r.bytes)
    .toSorted((a, b) => (b.bytes ?? 0) - (a.bytes ?? 0))
    .map((r) => r.key)
  const sized: Sized[] = rows
    .map((row) => {
      const rank = largest.indexOf(row.key)
      return {
        row,
        bytes: row.bytes,
        part: rank < 0 ? -1 : Math.min(rank, METER_PARTS),
      }
    })
    // Unused first, then the largest.
    .toSorted(
      (a, b) =>
        Number(isUnused(b.row)) - Number(isUnused(a.row)) ||
        (b.bytes ?? 0) - (a.bytes ?? 0) ||
        a.row.key.localeCompare(b.row.key),
    )
  const parts = Array.from({ length: METER_PARTS + 1 }, (_, part) =>
    sized.filter((s) => s.part === part).reduce((sum, s) => sum + (s.bytes ?? 0), 0),
  )
  const { bytes, unused } = storageTotals(rows)
  return { sized, parts, total: bytes ?? 0, known: bytes !== undefined, unused }
}

const volumeNames = (row: StorageRow) => row.claims.map((claim) => claim.name).join(", ")

/** A volume's name: its database's, else the claim's with the services that mount it. */
function VolumeName({ project, row }: { project: string; row: StorageRow }) {
  const [claim] = row.claims
  const services = row.claims.flatMap((c) => c.services)
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      {row.database ? (
        <>
          <Link
            {...databaseLink(project, row.database)}
            className="truncate hover:underline"
            translate="no"
          >
            <span className="type-mono">{row.database.name}</span>{" "}
            <span className="text-muted-foreground">({engineName(row.database.engine)})</span>
          </Link>
          <span className="truncate type-meta type-mono text-muted-foreground" translate="no">
            {volumeNames(row)}
          </span>
        </>
      ) : (
        <>
          <span className="truncate type-mono" translate="no">
            {claim?.name}
          </span>
          {services.length > 0 ? (
            <span className="truncate type-meta text-muted-foreground">
              {services.map((service, j) => (
                <span key={serviceId(service)}>
                  {j > 0 ? ", " : ""}
                  <Link
                    {...serviceLink(project, service, { tab: "storage" })}
                    className="hover:text-foreground hover:underline"
                    translate="no"
                  >
                    {serviceTitle(service)}
                  </Link>
                </span>
              ))}
            </span>
          ) : null}
        </>
      )}
    </div>
  )
}

function VolumeRow({ project, volume }: { project: string; volume: Sized }) {
  const t = useT()
  const { memoryParts, amount } = useQuantityFormat()
  const { row, bytes, part } = volume
  const [claim] = row.claims
  const [value, unit] = bytes !== undefined ? memoryParts(bytes) : [undefined, undefined]
  return (
    <li className={sideRow}>
      <span
        aria-hidden="true"
        className={cn(
          "size-2 shrink-0",
          part >= 0 ? meterPartTone(part) : "hairline-ring ring-idle ring-inset",
        )}
      />
      <VolumeName project={project} row={row} />
      {isUnused(row) ? (
        <Tooltip content={t("storage.notMounted")}>
          <span className="flex shrink-0">
            <StatusPill health="warn" size="sm" dot={false}>
              {t("resource.unused")}
            </StatusPill>
          </span>
        </Tooltip>
      ) : value ? (
        <span className="shrink-0">
          {value} <span className="type-meta text-muted-foreground">{unit}</span>
        </span>
      ) : (
        <span className="shrink-0 text-muted-foreground">
          {claim?.size ? amount(claim.size, "bytes") : "—"}
        </span>
      )}
    </li>
  )
}

function VolumeList({
  project,
  volumes,
  needle = "",
}: {
  project: string
  volumes: Sized[]
  needle?: string
}) {
  const t = useT()
  const rows = volumes.filter(
    (v) =>
      !needle ||
      [
        v.row.database?.name ?? "",
        ...v.row.claims.flatMap((c) => [
          c.name,
          ...c.services.flatMap((s) => [s.name, serviceTitle(s)]),
        ]),
      ]
        .join(" ")
        .toLowerCase()
        .includes(needle),
  )
  if (rows.length === 0)
    return <p className="type-meta text-muted-foreground">{t("storage.noMatch")}</p>
  return (
    <ul className="flex flex-col">
      {rows.map((volume) => (
        <VolumeRow key={volume.row.key} project={project} volume={volume} />
      ))}
    </ul>
  )
}

/** Every volume, with the meter and a filter: the Storage drawer. */
function Storage({
  project,
  data,
  unread,
}: {
  project: string
  data: Project
  unread: Schemas.Status[]
}) {
  const t = useT()
  const { memoryParts } = useQuantityFormat()
  const [query, setQuery] = useState("")
  const { sized, parts, total, known } = useVolumes(project, data)
  const [totalValue, totalUnit] = memoryParts(total)
  return (
    <div className="flex flex-col gap-3">
      <UnreadKinds errors={unread} />
      {known ? (
        <p className="type-meta text-muted-foreground">
          {t("storage.onVolumes", `${totalValue} ${totalUnit}`, sized.length)}
        </p>
      ) : null}
      {total > 0 ? <MeterStack parts={parts} className="my-1.5" /> : null}
      <FilterBox value={query} onChange={setQuery} label={t("storage.filter")} />
      <VolumeList project={project} volumes={sized} needle={query.trim().toLowerCase()} />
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
      <UnreadKinds errors={data.errors} />
      <Unusable errors={data.providers.flatMap((p) => p.error ?? [])} />
    </div>
  )
}

/** What the project's services run without: the Suggestions drawer. */
export function SuggestionList({ project, data }: { project: string; data: Project }) {
  const t = useT()
  const gaps = useQuery(projectGapsQuery(project)).data
  if (!gaps) return null
  return (
    <>
      <GapList gaps={gaps.items} project={project} document={data} />
      {gaps.errors.length > 0 ? (
        <p className="type-meta text-muted-foreground">{t("gap.unreadable")}</p>
      ) : null}
    </>
  )
}

/** What Falco saw in the project's containers, when there is something to say. */
function useProjectAlerts(project: string) {
  const data = useQuery(projectAlertsQuery(project)).data
  if (!data) return undefined
  return data.items.length > 0 || unreadOf([data.error, ...data.errors]) ? data : undefined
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

export type ResourcePart = "alerts" | "domains" | "storage" | "objectStorage" | "backups"

interface Line {
  part: ResourcePart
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

/** The storage line: how many volumes, what they request, and how many nothing mounts. With
 * the volumes unreadable it stays, so the drawer can say why. */
function useStorageLine(
  project: string,
  data: Project,
  t: Translate,
  refused: boolean,
): Line | undefined {
  const { memoryParts } = useQuantityFormat()
  const { sized, total, known, unused } = useVolumes(project, data)
  if (sized.length === 0)
    return refused ? { part: "storage", title: t("tab.storage"), count: "—" } : undefined
  const [value, unit] = memoryParts(total)
  const detail = [
    ...(known ? [t("storage.requestedTotal", `${value} ${unit}`)] : []),
    ...(unused > 0 ? [t("resource.unusedCount", unused)] : []),
  ].join(t("common.sep"))
  return {
    part: "storage",
    title: t("tab.storage"),
    count: sized.length,
    ...(detail ? { detail } : {}),
  }
}

const alertsLine = (t: Translate, alerts: Schemas.RuntimeAlerts): Line => ({
  part: "alerts",
  title: t("alerts.title"),
  count: alerts.items.length > 0 ? folded(alerts.items).length : "—",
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
function useResourceLines(
  project: string,
  data: Project,
  refused: { routes: boolean; claims: boolean },
): Line[] {
  const t = useT()
  const alerts = useProjectAlerts(project)
  const stores = useObjectStorage(project).data
  const domains = projectDomains(data)
  const storage = useStorageLine(project, data, t, refused.claims)
  const backups = useBackupLine(project, t)
  const routesShown = domains.length > 0 || refused.routes || hasUnreadRoutes(data)
  return [
    ...(alerts ? [alertsLine(t, alerts)] : []),
    ...(routesShown ? [domainsLine(t, domains)] : []),
    ...(storage ? [storage] : []),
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

/** The whole list behind a line, for a drawer. */
export function ResourceBody({
  part,
  project,
  data,
  unreadable,
}: {
  part: ResourcePart
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  switch (part) {
    case "alerts":
      return <Alerts project={project} services={data.services} />
    case "domains":
      return (
        <Domains
          project={project}
          data={data}
          unread={errorsAmong(unreadable, [
            ...workloadKinds,
            ...refusedPlaces.endpoints,
            ...refusedPlaces.routes,
          ])}
        />
      )
    case "storage":
      return (
        <Storage
          project={project}
          data={data}
          unread={errorsAmong(unreadable, [...workloadKinds, ...refusedPlaces.claims])}
        />
      )
    case "objectStorage":
      return <ObjectStorageSection project={project} bare />
    case "backups":
      return <Backups project={project} />
  }
}

/**
 * The project's resources as one summary: runtime alerts, domains, storage, object storage and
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
  const [open, setOpen] = useState<ResourcePart>()
  const refused = (resources: readonly string[]) => refusedAmong(unreadable, resources)
  const lines = useResourceLines(project, data, {
    routes: refused(refusedPlaces.routes).length > 0,
    claims: refused(refusedPlaces.claims).length > 0,
  })
  if (lines.length === 0) return null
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
        {open ? (
          <ResourceBody part={open} project={project} data={data} unreadable={unreadable} />
        ) : null}
      </Drawer>
    </section>
  )
}
