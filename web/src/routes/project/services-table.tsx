import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, useNavigate, type LinkProps } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import DatabaseIcon from "~icons/ph/database"

import { usageQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { DatabaseState } from "@/components/databases"
import { useManyServers } from "@/components/many-servers"
import { NothingFound } from "@/components/empty-page"
import { SortHeading } from "@/components/sort-heading"
import { ServiceMenuButton, ServiceMenus, useServiceMenu } from "@/components/service-menu"
import { useServiceSelection } from "@/components/service-selection"

import { ServiceStatus, useStatusWord } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"
import { useT } from "@/i18n"
import { useMedia, WIDE, WIDER } from "@/lib/media"
import { databaseLink, serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { isNotInstalled, unreadError } from "@/lib/status"
import { cn } from "@/lib/utils"
import { dbWord, type Database } from "@/model/databases"
import { engineVersion } from "@/model/database-parts"
import { serviceTitle, domainsOf, statusOf, type Project, type Service } from "@/model/service"
import {
  foldedLength,
  isNumberSort,
  rowKey,
  rowHealthy,
  rowUnhealthy,
  rowRestarts,
  rowServers,
  rowsOf,
  rowType,
  rowUsage,
  sortRows,
  type NumberSort,
  type Row,
  type RowSort,
  type RowType,
} from "@/model/service-rows"
import type { ProjectUsage } from "@/model/usage"
import { storeTitle } from "@/model/rename"
import { FilterBox } from "@/routes/project/filter-box"
import type { ProjectSearch } from "@/routes/search"

const route = getRouteApi("/projects/$project")

/** A select's empty value means none. */
const NONE = "*"

/** A project with more rows than this gets the search, the filters and the number columns. */
const MANY_ROWS = 10

const typeLabels = {
  domain: "services.type.domain",
  internal: "services.type.internal",
  data: "services.type.data",
  jobs: "services.type.jobs",
} as const satisfies Record<RowType, string>

const numberLabels = {
  restarts: "metric.restarts",
  cpu: "cluster.cpu",
  memory: "cluster.memory",
} as const satisfies Record<NumberSort, string>

interface TableProps {
  project: string
  data: Project
  databases: readonly Database[]
  typed: string
}

export function ServicesTable(props: TableProps) {
  return (
    <ServiceMenus key={props.project} project={props.project} services={props.data.services}>
      <ServiceList {...props} />
    </ServiceMenus>
  )
}

function ServiceList({ project, data, databases, typed }: TableProps) {
  const t = useT()
  const search = route.useSearch()
  const navigate = useNavigate({ from: "/projects/$project" })
  const [query, setQuery] = useState(typed)
  const set: Patch = (patch) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })

  const all = rowsOf(data.services, databases)
  const many = all.length > MANY_ROWS
  const { numbers, columns, usage, reading } = useNumbers(project, many, search.sort)
  const servers = useServers(all, many)

  const { order, underState } = orderOf(search, numbers, columns, set)
  // A project too small for the tools has no filter either, whatever its address says.
  const matching = useMatching(data, all, servers.known, many ? { ...search, q: query } : {})
  const rows = sortRows(matching, order.sort, order.reversed, { network: data, usage })

  const [expanded, setExpanded] = useState(false)
  const folded = foldedLength(rows)
  const shown = expanded ? rows : rows.slice(0, folded)
  const selection = useServiceSelection(
    data.services,
    rows.flatMap((r) => r.service ?? []),
    shown.flatMap((r) => r.service ?? []),
  )
  const clear = () => {
    setQuery("")
    set({ q: undefined, status: undefined, type: undefined })
  }

  return (
    <div className="flex flex-col gap-3" onKeyDown={selection.keys}>
      {many ? (
        <Tools
          query={query}
          servers={servers.known}
          onQuery={(value) => {
            setQuery(value)
            set({ q: value || undefined })
          }}
          status={search.status}
          type={search.type}
          unhealthy={all.filter(rowUnhealthy).length}
          numbers={numbers}
          order={order}
        />
      ) : null}

      {rows.length === 0 && many ? (
        <NothingFound
          title={t("services.noMatch")}
          query={query}
          clear={t("common.clearFilters")}
          onClear={clear}
        />
      ) : (
        <Listing
          project={project}
          data={data}
          shown={shown}
          selection={selection}
          more={rows.length - folded}
          expanded={expanded}
          setExpanded={setExpanded}
          order={order}
          columns={columns}
          servers={servers}
          cells={(row) => (
            <Cells
              row={row}
              columns={columns}
              underState={underState}
              server={servers.column}
              usage={usage}
              reading={reading}
            />
          )}
        />
      )}
      {selection.bar}
    </div>
  )
}

/** The table: the first rows, then a button for the rest. */
function Listing({
  project,
  data,
  shown,
  selection,
  more,
  expanded,
  setExpanded,
  order,
  columns,
  servers,
  cells,
}: {
  project: string
  data: Project
  shown: Row[]
  selection: ReturnType<typeof useServiceSelection>
  more: number
  expanded: boolean
  setExpanded: (value: boolean) => void
  order: Order
  columns: NumberSort[]
  servers: Servers
  cells: (row: Row) => ReactNode
}) {
  const t = useT()
  const under = (row: Row) =>
    servers.known && !servers.column ? <ServerNames row={row} className="block type-meta" /> : null
  return (
    <div className="overflow-hidden rounded-xl border border-v2-border bg-card">
      <div className="relative max-h-frame overflow-auto">
        <table className="w-full table-fixed text-sm" aria-label={t("project.services")}>
          <thead className="sticky top-0 z-10 bg-card">
            <tr>
              <SortHead order={order} by="name" label={t("data.name")} className="pl-4" />
              <SortHead order={order} by="status" label={t("table.status")} />
              {servers.column ? (
                <SortHead order={order} by="server" label={t("table.server")} className="w-40" />
              ) : null}
              {columns.map((key) => (
                <SortHead
                  key={key}
                  order={order}
                  by={key}
                  label={t(numberLabels[key])}
                  className="w-28 text-right"
                />
              ))}
              <SortHead
                order={order}
                by="domain"
                label={t("table.domain")}
                className="pr-4 max-sm:hidden"
              />
              <th className="w-11 shadow-rule" aria-label={t("service.more")} />
            </tr>
          </thead>
          <tbody className="divide-y">
            {shown.map((row) =>
              row.database ? (
                <DatabaseLine
                  key={rowKey(row)}
                  project={project}
                  database={row.database}
                  under={under(row)}
                >
                  {cells(row)}
                </DatabaseLine>
              ) : (
                <ServiceLine
                  key={rowKey(row)}
                  project={project}
                  data={data}
                  service={row.service}
                  selection={selection}
                  under={under(row)}
                >
                  {cells(row)}
                </ServiceLine>
              ),
            )}
          </tbody>
        </table>
      </div>
      {more > 0 ? (
        // The padding leaves room for the focus outline inside the clipped card.
        <div className="border-t p-1">
          <Button
            variant="ghost"
            size="sm"
            className="w-full"
            aria-expanded={expanded}
            onClick={() => setExpanded(!expanded)}
          >
            {expanded ? t("services.showFewer") : t("services.showMore", more)}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

interface Servers {
  /** There are several, so a row says where it runs. */
  known: boolean
  /** In a column of its own, else under the name. */
  column: boolean
}

function useServers(rows: readonly Row[], numbers: boolean): Servers {
  const wide = useMedia(WIDE)
  const wider = useMedia(WIDER)
  // Someone who may not list the servers still sees them by the replicas.
  const known = useManyServers() || new Set(rows.flatMap(rowServers)).size > 1
  return { known, column: known && (numbers ? wider : wide) }
}

/** More servers than this are counted; the service's own page names them. */
const NAMED_SERVERS = 3

/** The servers a row runs on; nothing when no replica runs. */
function ServerNames({ row, className }: { row: Row; className?: string }) {
  const t = useT()
  const names = rowServers(row)
  if (names.length === 0) return null
  const few = names.length <= NAMED_SERVERS
  return (
    <span
      className={cn("wrap-anywhere text-muted-foreground", className)}
      translate={few ? "no" : undefined}
    >
      {few ? names.join(", ") : t("services.servers", names.length)}
    </span>
  )
}

type Patch = (patch: Partial<ProjectSearch>) => void

interface Order {
  sort: RowSort
  reversed: boolean
  set: Patch
}

/** The numbers a project of this size can show and sort by, those with a column at this width,
 * and the usage read for them. */
function useNumbers(project: string, many: boolean, chosen: RowSort | undefined) {
  const wide = useMedia(WIDE)
  const wider = useMedia(WIDER)
  const read = useQuery({
    ...usageQuery(project),
    enabled: many && (wide || isNumberSort(chosen)),
    // Read with the page, not polled while it stays open.
    refetchInterval: false,
  })
  // Without metrics-server there is no CPU or memory to show or to sort by.
  const absent = isNotInstalled(unreadError(read.data?.pods))
  const numbers: NumberSort[] = !many ? [] : absent ? ["restarts"] : ["restarts", "cpu", "memory"]
  const columns = numbers.filter((key) => (key === "restarts" ? wider : wide))
  return { numbers, columns, usage: read.data, reading: read.isLoading }
}

/** The rows that the search, the state and the type leave. */
function useMatching(
  data: Project,
  rows: Row[],
  servers: boolean,
  { q, status, type }: Pick<ProjectSearch, "q" | "status" | "type">,
): Row[] {
  const t = useT()
  const word = useStatusWord()
  const needle = q?.trim().toLowerCase()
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
  return rows.filter((row) => {
    if (status === "unhealthy" && !rowUnhealthy(row)) return false
    if (status === "healthy" && !rowHealthy(row)) return false
    if (type && rowType(data, row) !== type) return false
    return (
      !needle ||
      [...words(row), ...(servers ? rowServers(row) : [])].join(" ").toLowerCase().includes(needle)
    )
  })
}

/** The search, the filters and, where no header sorts by number, the menu that does. */
function Tools({
  query,
  servers,
  onQuery,
  status,
  type,
  unhealthy,
  numbers,
  order: { sort, reversed, set },
}: {
  query: string
  servers: boolean
  onQuery: (value: string) => void
  status: ProjectSearch["status"]
  type: ProjectSearch["type"]
  unhealthy: number
  numbers: NumberSort[]
  order: Order
}) {
  const t = useT()
  const wide = useMedia(WIDE)
  return (
    <div className="flex flex-wrap items-center gap-2">
      <FilterBox
        value={query}
        onChange={onQuery}
        label={t(servers ? "services.search.servers" : "services.search")}
        slash
        className="sm:w-72"
      />
      <Segmented
        label={t("table.status")}
        value={status ?? "all"}
        onChange={(value) => set({ status: value === "all" ? undefined : value })}
        options={[
          { value: "all", label: t("common.all") },
          {
            value: "unhealthy",
            label: (
              <>
                {t("services.unhealthy")}
                <span className="tabular-nums opacity-60">{unhealthy}</span>
              </>
            ),
          },
          { value: "healthy", label: t("services.healthy") },
        ]}
      />
      <div className="flex flex-wrap items-center gap-2 sm:ml-auto">
        <Select
          size="sm"
          value={type ?? NONE}
          onValueChange={(next) => set({ type: next === NONE ? undefined : (next as RowType) })}
          aria-label={t("services.type")}
          items={[
            { value: NONE, label: t("services.allTypes") },
            ...Object.entries(typeLabels).map(([value, key]) => ({ value, label: t(key) })),
          ]}
        />
        {wide ? null : (
          <Select
            size="sm"
            value={isNumberSort(sort) ? sort : NONE}
            onValueChange={(next) =>
              set({ sort: next === NONE ? undefined : (next as NumberSort), desc: undefined })
            }
            aria-label={t("services.sortNumber")}
            items={[
              { value: NONE, label: t("services.sortNumber") },
              ...numbers.map((key) => ({
                value: key,
                label: t(
                  sort === key && reversed ? `services.least.${key}` : `services.most.${key}`,
                ),
              })),
            ]}
          />
        )}
      </div>
    </div>
  )
}

/** A column header that sorts; a second click turns the order around. */
function SortHead({
  order: { sort, reversed, set },
  by,
  label,
  className,
}: {
  order: Order
  by: RowSort
  label: string
  className?: string
}) {
  const active = sort === by
  // The order shown, which aria-sort states (https://www.w3.org/TR/wai-aria-1.2/#aria-sort).
  const descending = isNumberSort(sort) !== reversed
  return (
    <SortHeading
      active={active}
      descending={descending}
      label={label}
      className={className}
      onSort={() => set({ sort: by, desc: active && !reversed ? true : undefined })}
    />
  )
}

/** A row's state and its number columns. */
function Cells({
  row,
  columns,
  underState,
  server,
  usage,
  reading,
}: {
  row: Row
  columns: NumberSort[]
  underState: NumberSort | undefined
  server: boolean
  usage: ProjectUsage | undefined
  reading: boolean
}) {
  const t = useT()
  const format = useQuantityFormat()
  /** `undefined` when it was not measured, `null` while it is being read. */
  const text = (key: NumberSort) => {
    if (key === "restarts") return String(rowRestarts(row))
    if (reading) return null
    const used = rowUsage(row, usage)?.[key]
    if (used === undefined) return undefined
    return key === "cpu" ? format.cpu(used) : format.memory(used)
  }
  const under = underState && text(underState)
  return (
    <>
      <td className="px-3 py-3">
        {row.database ? (
          <DatabaseState database={row.database} />
        ) : (
          <ServiceStatus status={statusOf(row.service)} size="sm" />
        )}
        {underState && under !== null ? (
          <span className="block type-meta text-muted-foreground tabular-nums">
            {underState === "restarts" ? (
              t("pod.restarts", rowRestarts(row))
            ) : (
              <>
                {t(numberLabels[underState])} {under ?? <Unmeasured />}
              </>
            )}
          </span>
        ) : null}
      </td>
      {server ? (
        <td className="px-3 py-3">
          {rowServers(row).length > 0 ? <ServerNames row={row} /> : dash}
        </td>
      ) : null}
      {columns.map((key) => {
        const value = text(key)
        return (
          <td
            key={key}
            className={cn(
              "px-3 py-3 text-right tabular-nums",
              value === "0" && "text-muted-foreground",
            )}
          >
            {value === undefined ? <Unmeasured /> : value}
          </td>
        )
      })}
    </>
  )
}

const dash = <span className="text-xs text-muted-foreground">—</span>

/** A number that was not read, which is not zero. */
function Unmeasured() {
  const t = useT()
  return (
    <span className="text-xs text-muted-foreground" title={t("services.notMeasured")}>
      <span aria-hidden="true">—</span>
      <span className="sr-only">{t("services.notMeasured")}</span>
    </span>
  )
}

function NameCell({
  link,
  title,
  icon,
  under,
  children,
}: {
  link: LinkProps
  title: string
  icon: ReactNode
  under: ReactNode
  children: ReactNode
}) {
  return (
    <td className="py-3 pr-3 pl-4">
      <Link {...link} className="flex min-w-0 items-center gap-2.5 rounded-md" title={title}>
        {icon}
        <span className="truncate font-medium hover:underline" translate="no">
          {children}
        </span>
      </Link>
      {under ? <div className="pl-7.5">{under}</div> : null}
    </td>
  )
}

function ServiceLine({
  project,
  data,
  service,
  selection,
  under,
  children,
}: {
  project: string
  data: Project
  service: Service
  selection: ReturnType<typeof useServiceSelection>
  under: ReactNode
  children: ReactNode
}) {
  const row = selection.row(service)
  const menu = useServiceMenu(row.target)
  return (
    <tr
      {...menu.handlers}
      aria-selected={row.checked}
      className={cn("group/row relative", row.checked ? "bg-(--brand-soft)" : "hover:bg-hover")}
    >
      <td className="py-3 pr-3 pl-4">
        <div className="flex min-w-0 items-center gap-2.5">
          {row.icon}
          <div className="min-w-0">
            <Link
              {...serviceLink(project, service)}
              title={service.name}
              onClick={row.click}
              className="block font-medium after:absolute after:inset-0 hover:underline"
            >
              <span className="block truncate" translate="no">
                {row.name}
              </span>
            </Link>
            {under}
          </div>
        </div>
      </td>
      {children}
      <DomainCell hosts={domainsOf(data, service).map((d) => d.host)} />
      <td className="pr-2">
        <ServiceMenuButton name={row.control} onClick={menu.button} />
      </td>
    </tr>
  )
}

/** The first domain, and how many more the service has. */
function DomainCell({ hosts }: { hosts: string[] }) {
  const t = useT()
  const [first, ...others] = hosts
  return (
    <td className="py-3 pr-4 pl-3 max-sm:hidden">
      {first ? (
        <span className="flex min-w-0 flex-col">
          <span className="truncate type-mono text-muted-foreground" translate="no" title={first}>
            {first}
          </span>
          {others.length > 0 ? (
            <span className="type-meta text-muted-foreground" title={others.join("\n")}>
              {t("services.moreDomains", others.length)}
            </span>
          ) : null}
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
  under,
  children,
}: {
  project: string
  database: Database
  under: ReactNode
  children: ReactNode
}) {
  return (
    <tr className="hover:bg-hover">
      <NameCell
        link={databaseLink(project, database)}
        title={database.name}
        icon={
          <span className="grid size-5 shrink-0 place-items-center">
            <DatabaseIcon aria-hidden="true" className="size-3.5 text-muted-foreground" />
          </span>
        }
        under={under}
      >
        {storeTitle(database)}
      </NameCell>
      {children}
      <DomainCell hosts={[]} />
      <td />
    </tr>
  )
}

function orderOf(search: ProjectSearch, numbers: NumberSort[], columns: NumberSort[], set: Patch) {
  const offered = !isNumberSort(search.sort) || numbers.includes(search.sort)
  const sort: RowSort = (offered ? search.sort : undefined) ?? "status"
  const reversed = offered && search.desc === true
  const order: Order = { sort, reversed, set }
  /** The number sorted by when no column shows it. */
  const underState = isNumberSort(sort) && !columns.includes(sort) ? sort : undefined

  return { order, underState }
}
