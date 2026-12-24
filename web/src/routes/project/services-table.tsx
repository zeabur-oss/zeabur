import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, useNavigate } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpIcon from "~icons/ph/caret-up"
import CaretUpDownIcon from "~icons/ph/caret-up-down"
import DatabaseIcon from "~icons/ph/database"
import GlobeIcon from "~icons/ph/globe"

import { Segmented } from "@/components/bits"
import { DatabaseState, EngineVersion } from "@/components/databases"
import { PodCells } from "@/components/pods"
import { ServiceIcon } from "@/components/service-icon"
import { ServiceStatus, StatusDot, useStatusWord } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"
import { useT } from "@/i18n"
import { usageQuery } from "@/api/queries"
import type { Schemas } from "@/api/client"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { PHONE, useMedia } from "@/lib/media"
import { databaseLink, serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import { listItems } from "@/lib/status"
import { dbWord, type Database } from "@/model/databases"
import { engineVersion } from "@/model/database-parts"
import {
  serviceTitle,
  domainsOf,
  imageTag,
  needsAttention,
  replicaCounts,
  statusOf,
  type Health,
  type Project,
  type Service,
} from "@/model/service"
import {
  compareRows,
  rowHealth,
  rowKey,
  rowKind,
  rowHealthy,
  rowName,
  rowNeedsAttention,
  rowRestarts,
  rowsOf,
  type Row,
} from "@/model/service-rows"
import { serviceUsage } from "@/model/usage"
import { storeTitle } from "@/model/rename"
import { FilterBox } from "@/routes/project/filter-box"
import type { ProjectSearch, SortKey } from "@/routes/search"

const route = getRouteApi("/projects/$project")

/** A select's empty value means none. */
const ALL_KINDS = "*"

const largestFirst: ReadonlySet<SortKey> = new Set(["restarts"])

export function ServicesTable({
  project,
  data,
  databases,
  typed,
}: {
  project: string
  data: Project
  databases: readonly Database[]
  typed: string
}) {
  const t = useT()
  const word = useStatusWord()
  const search = route.useSearch()
  const navigate = useNavigate({ from: "/projects/$project" })
  // Read with the project; a service's own Usage tab keeps measuring.
  const usageRead = useQuery({ ...usageQuery(project), refetchInterval: false })
  const usage = usageRead.data
  // The columns are held while metrics-server answers, so they do not push the rest aside.
  const measuring = usageRead.isPending
  const live = measuring || listItems(usage?.pods) !== undefined
  const [query, setQuery] = useState(typed)
  const phone = useMedia(PHONE)
  const set = (patch: Partial<ProjectSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })

  const sort = search.sort ?? "status"
  // `descending` is the order shown, which aria-sort states
  // (https://www.w3.org/TR/wai-aria-1.2/#aria-sort).
  const descending = largestFirst.has(sort) !== (search.desc === true)
  const all = rowsOf(data.services, databases)
  const kinds = [...new Set(all.map(rowKind))].toSorted()
  const needle = query.trim().toLowerCase()
  const words = ({ service, database }: Row) =>
    database
      ? [
          storeTitle(database),
          database.name,
          database.kind,
          engineVersion(database),
          t(dbWord(database.status)),
        ]
      : [
          serviceTitle(service),
          service.name,
          service.kind,
          service.image ?? "",
          word(statusOf(service)),
          ...domainsOf(data, service).map((d) => d.host),
        ]
  const rows = all
    .filter((row) => {
      if (search.status === "attention" && !rowNeedsAttention(row)) return false
      if (search.status === "healthy" && !rowHealthy(row)) return false
      if (search.kind && rowKind(row) !== search.kind) return false
      if (!needle) return true
      return words(row).join(" ").toLowerCase().includes(needle)
    })
    .toSorted((a, b) => {
      const order = compareRows(sort, a, b)
      return (descending ? -order : order) || rowName(a).localeCompare(rowName(b))
    })
  const attention = all.filter((row) => rowNeedsAttention(row)).length

  const head =
    "px-3 py-2 text-left type-meta font-medium text-muted-foreground whitespace-nowrap shadow-rule"
  const sortable = (key: SortKey, label: string, className?: string) => {
    const active = sort === key
    const SortIcon = active ? (descending ? CaretUpIcon : CaretDownIcon) : CaretUpDownIcon
    return (
      <th
        className={cn(head, className)}
        aria-sort={active ? (descending ? "descending" : "ascending") : undefined}
      >
        <button
          type="button"
          onClick={() =>
            set(active ? { desc: search.desc ? undefined : true } : { sort: key, desc: undefined })
          }
          className="inline-flex items-center gap-1 rounded hover:text-foreground"
        >
          {label}
          <SortIcon className={cn("size-3", !active && "opacity-40")} aria-hidden="true" />
        </button>
      </th>
    )
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <FilterBox
          value={query}
          onChange={(value) => {
            setQuery(value)
            set({ q: value || undefined })
          }}
          label={t("services.search")}
          slash
          className="sm:w-64"
        />
        <Segmented
          label={t("table.status")}
          value={search.status ?? "all"}
          onChange={(value) => set({ status: value === "all" ? undefined : value })}
          options={[
            { value: "all", label: t("common.all") },
            {
              value: "attention",
              label: (
                <>
                  {t("services.attention")}
                  <span className="tabular-nums opacity-60">{attention}</span>
                </>
              ),
            },
            { value: "healthy", label: t("services.healthy") },
          ]}
        />
        {phone ? null : (
          <Select
            size="sm"
            value={search.kind ?? ALL_KINDS}
            onValueChange={(kind) => set({ kind: kind === ALL_KINDS ? undefined : kind })}
            aria-label={t("table.kind")}
            items={[
              { value: ALL_KINDS, label: t("services.allKinds") },
              ...kinds.map((kind) => ({ value: kind, label: kind })),
            ]}
          />
        )}
        <span className="ml-auto text-xs text-muted-foreground tabular-nums">
          {t("services.count", rows.length, all.length)}
        </span>
      </div>

      {phone ? (
        <ServiceLines project={project} data={data} rows={rows} />
      ) : (
        <div className="relative max-h-frame overflow-auto rounded-xl border border-v2-border bg-card">
          <table className="w-full min-w-180 text-sm" aria-label={t("project.services")}>
            <thead className="sticky top-0 z-1 bg-card">
              <tr>
                {sortable("name", t("table.service"), "pl-4")}
                {sortable("status", t("table.status"))}
                {sortable("ready", t("table.pods"))}
                {sortable("restarts", t("table.restarts"), "text-right")}
                {live ? (
                  <>
                    <th className={cn(head, "w-20 text-right")}>{t("resources.cpu")}</th>
                    <th className={cn(head, "w-20 text-right")}>{t("resources.memory")}</th>
                  </>
                ) : null}
                <th className={cn(head, "pr-4")}>{t("table.domain")}</th>
              </tr>
            </thead>
            <tbody className="divide-y">
              {rows.length === 0 ? (
                <tr>
                  <td
                    colSpan={live ? 7 : 5}
                    className="px-4 py-6 text-center text-sm text-muted-foreground"
                  >
                    {t("services.noMatch")}
                  </td>
                </tr>
              ) : null}
              {rows.map((row) =>
                row.database ? (
                  <DatabaseLine
                    key={rowKey(row)}
                    project={project}
                    database={row.database}
                    live={live}
                  />
                ) : (
                  <ServiceLine
                    key={rowKey(row)}
                    project={project}
                    data={data}
                    service={row.service}
                    live={live}
                    measuring={measuring}
                    usage={usage}
                  />
                ),
              )}
            </tbody>
          </table>
        </div>
      )}
    </div>
  )
}

const dash = <span className="text-xs text-muted-foreground">—</span>

function Restarts({ count, health }: { count: number; health: Health }) {
  return (
    <td
      className={cn(
        "px-3 py-2 text-right tabular-nums",
        count === 0 && "text-muted-foreground",
        health === "fail" && count > 0 && "font-medium text-fail",
      )}
    >
      {count}
    </td>
  )
}

function ServiceLine({
  project,
  data,
  service,
  live,
  measuring,
  usage,
}: {
  project: string
  data: Project
  service: Service
  live: boolean
  measuring: boolean
  usage?: Schemas.ProjectUsage
}) {
  const status = statusOf(service)
  const domain = domainsOf(data, service)[0]
  const used = live ? serviceUsage(service, usage) : undefined
  return (
    <tr className="hover:bg-hover">
      <td className="max-w-56 py-2 pr-3 pl-4">
        <Link
          {...serviceLink(project, service)}
          className="flex items-center gap-2.5 rounded-md"
          title={service.name}
        >
          <ServiceIcon service={service} size="sm" />
          <span className="flex min-w-0 flex-col leading-tight">
            <span className="truncate font-medium hover:underline" translate="no">
              {serviceTitle(service)}
            </span>
            {service.image ? (
              <span
                className="truncate font-mono type-micro leading-tight text-muted-foreground"
                translate="no"
              >
                {imageTag(service.image)}
              </span>
            ) : null}
          </span>
        </Link>
      </td>
      <td className="px-3 py-2">
        <ServiceStatus status={status} size="sm" />
      </td>
      <td className="px-3 py-2">
        <PodCells
          pods={service.pods}
          counts={replicaCounts(service)}
          logsOf={{ project, service }}
        />
      </td>
      <Restarts count={rowRestarts({ service })} health={status.health} />
      {live ? <UsageCells used={used} measuring={measuring} /> : null}
      <DomainCell host={domain?.host} />
    </tr>
  )
}

function UsageCells({
  used,
  measuring,
}: {
  used: ReturnType<typeof serviceUsage>
  measuring: boolean
}) {
  const t = useT()
  const f = useQuantityFormat()
  const cpu = used?.cpu
  const memory = used?.memory
  const oom = used?.outOfMemory ?? false
  return (
    <>
      <MeasuredCell measuring={measuring} text={cpu === undefined ? undefined : f.cpu(cpu)} />
      <MeasuredCell
        measuring={measuring}
        text={memory === undefined ? undefined : f.memory(memory)}
        className={oom ? "font-medium text-fail-strong" : undefined}
      >
        {oom ? <span className="sr-only">{` ${t("usage.note.oom")}`}</span> : null}
      </MeasuredCell>
    </>
  )
}

function MeasuredCell({
  measuring,
  text,
  className,
  children,
}: {
  measuring: boolean
  text?: string
  className?: string
  children?: ReactNode
}) {
  return (
    <td className={cn("px-3 py-2 text-right whitespace-nowrap tabular-nums", className)}>
      {measuring ? <Skeleton className="ml-auto h-4 w-10" /> : (text ?? dash)}
      {children}
    </td>
  )
}

function DomainCell({ host }: { host?: string }) {
  return (
    <td className="max-w-40 py-2 pr-4 pl-3">
      {host ? (
        <span className="flex items-center gap-1.5 text-xs">
          <GlobeIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
          <span className="truncate font-mono" translate="no">
            {host}
          </span>
        </span>
      ) : (
        dash
      )}
    </td>
  )
}

/** A database an operator runs, as a row of the services table. */
function DatabaseLine({
  project,
  database,
  live,
}: {
  project: string
  database: Database
  live: boolean
}) {
  return (
    <tr className="hover:bg-hover">
      <td className="max-w-56 py-2 pr-3 pl-4">
        <Link
          {...databaseLink(project, database)}
          className="flex items-center gap-2.5 rounded-md"
          title={database.name}
        >
          <DatabaseIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
          <span className="flex min-w-0 flex-col leading-tight">
            <span className="truncate font-medium hover:underline" translate="no">
              {storeTitle(database)}
            </span>
            <span className="truncate type-micro leading-tight text-muted-foreground">
              <EngineVersion database={database} />
            </span>
          </span>
        </Link>
      </td>
      <td className="px-3 py-2">
        <DatabaseState database={database} />
      </td>
      <td className="px-3 py-2">
        <PodCells
          pods={database.pods}
          counts={{ ready: database.ready, desired: database.members }}
        />
      </td>
      <Restarts count={rowRestarts({ database })} health={database.status.health} />
      {live ? (
        <>
          <td className="px-3 py-2 text-right">{dash}</td>
          <td className="px-3 py-2 text-right">{dash}</td>
        </>
      ) : null}
      <td className="max-w-40 py-2 pr-4 pl-3">{dash}</td>
    </tr>
  )
}

/** Rows a phone lists past the ones that need attention, before "Show all". */
const PHONE_ROWS = 10

/** On a phone, one line per service: its status, name, status word and one fact. */
function ServiceLines({ project, data, rows }: { project: string; data: Project; rows: Row[] }) {
  const t = useT()
  const word = useStatusWord()
  const [all, setAll] = useState(false)
  const trouble = rows.filter((row) => rowNeedsAttention(row)).length
  const limit = trouble + PHONE_ROWS
  const shown = all || rows.length <= limit + 1 ? rows : rows.slice(0, limit)
  if (rows.length === 0)
    return <p className="py-4 text-center text-sm text-muted-foreground">{t("services.noMatch")}</p>
  const line = ({ service, database }: Row) => {
    if (database)
      return {
        link: databaseLink(project, database),
        said: t(dbWord(database.status)),
        fact: t("attention.ready", database.ready, database.members),
      }
    const status = statusOf(service)
    const domain = domainsOf(data, service)[0]
    return {
      link: serviceLink(project, service),
      said: word(status),
      fact:
        needsAttention(status) || !domain
          ? status.desired !== undefined
            ? t("attention.ready", status.ready ?? 0, status.desired)
            : undefined
          : domain.host,
    }
  }
  return (
    <div className="flex flex-col gap-1">
      <ul
        aria-label={t("project.services")}
        className="flex flex-col rounded-xl border border-v2-border bg-card"
      >
        {shown.map((row) => {
          const health = rowHealth(row)
          const { link, said, fact } = line(row)
          return (
            <li key={rowKey(row)} className="border-t border-rule first:border-t-0">
              <Link
                {...link}
                className="flex min-w-0 items-center gap-2.5 px-3 py-2.5 focus-inset hover:bg-hover"
              >
                <StatusDot health={health} />
                <span className="min-w-0 flex-1 truncate font-medium" translate="no">
                  {rowName(row)}
                </span>
                <span
                  className={cn(
                    "shrink-0 type-meta",
                    health === "fail" ? "text-fail" : "text-muted-foreground",
                  )}
                >
                  {said}
                </span>
                {fact ? (
                  <span
                    className="max-w-28 shrink truncate type-meta text-muted-foreground tabular-nums"
                    translate="no"
                  >
                    {fact}
                  </span>
                ) : null}
              </Link>
            </li>
          )
        })}
      </ul>
      {shown.length < rows.length || all ? (
        <Button
          variant="ghost"
          size="xs"
          className="-ml-2.5 self-start"
          onClick={() => setAll(!all)}
        >
          {all ? t("services.showFewer") : t("services.showAll", rows.length)}
        </Button>
      ) : null}
    </div>
  )
}
