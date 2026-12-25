import { getRouteApi, Link, useNavigate, type LinkProps } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpIcon from "~icons/ph/caret-up"
import CaretUpDownIcon from "~icons/ph/caret-up-down"
import DatabaseIcon from "~icons/ph/database"

import { Segmented } from "@/components/bits"
import { DatabaseState } from "@/components/databases"
import { NothingFound } from "@/components/empty-page"
import { ServiceIcon } from "@/components/service-icon"
import { ServiceStatus, useStatusWord } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"
import { useT } from "@/i18n"
import { PHONE, useMedia } from "@/lib/media"
import { databaseLink, serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { dbWord, type Database } from "@/model/databases"
import { engineVersion } from "@/model/database-parts"
import { serviceTitle, domainsOf, statusOf, type Project, type Service } from "@/model/service"
import {
  compareRows,
  rowKey,
  rowKind,
  rowHealthy,
  rowName,
  rowNeedsAttention,
  rowsOf,
  type Row,
} from "@/model/service-rows"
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
  // A phone folds the list past the rows that need attention.
  const [expanded, setExpanded] = useState(false)
  const limit = rows.filter((row) => rowNeedsAttention(row)).length + PHONE_ROWS
  const shown = !phone || expanded || rows.length <= limit + 1 ? rows : rows.slice(0, limit)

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

      {rows.length === 0 ? (
        <NothingFound
          title={t("services.noMatch")}
          query={query}
          clear={t("common.clearFilters")}
          onClear={() => {
            setQuery("")
            set({ q: undefined, status: undefined, kind: undefined })
          }}
        />
      ) : (
        <div className="relative max-h-frame overflow-auto rounded-xl border border-v2-border bg-card">
          <table className="w-full table-fixed text-sm" aria-label={t("project.services")}>
            <thead className="sticky top-0 z-1 bg-card">
              <tr>
                {sortable("name", t("data.name"), "pl-4")}
                {sortable("status", t("table.status"))}
                <th className={cn(head, "pr-4 max-sm:hidden")}>{t("table.domain")}</th>
              </tr>
            </thead>
            <tbody className="divide-y">
              {shown.map((row) =>
                row.database ? (
                  <DatabaseLine key={rowKey(row)} project={project} database={row.database} />
                ) : (
                  <ServiceLine
                    key={rowKey(row)}
                    project={project}
                    data={data}
                    service={row.service}
                  />
                ),
              )}
            </tbody>
          </table>
        </div>
      )}
      {shown.length < rows.length || (phone && expanded) ? (
        <Button
          variant="ghost"
          size="xs"
          className="-ml-2.5 self-start"
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? t("services.showFewer") : t("services.showAll", rows.length)}
        </Button>
      ) : null}
    </div>
  )
}

const dash = <span className="text-xs text-muted-foreground">—</span>

/** Rows a phone lists past the ones that need attention, before "Show all". */
const PHONE_ROWS = 10

function NameCell({
  link,
  title,
  icon,
  children,
}: {
  link: LinkProps
  title: string
  icon: ReactNode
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
    </td>
  )
}

function ServiceLine({
  project,
  data,
  service,
}: {
  project: string
  data: Project
  service: Service
}) {
  return (
    <tr className="hover:bg-hover">
      <NameCell
        link={serviceLink(project, service)}
        title={service.name}
        icon={<ServiceIcon service={service} size="sm" />}
      >
        {serviceTitle(service)}
      </NameCell>
      <td className="px-3 py-3">
        <ServiceStatus status={statusOf(service)} size="sm" />
      </td>
      <DomainCell hosts={domainsOf(data, service).map((d) => d.host)} />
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
function DatabaseLine({ project, database }: { project: string; database: Database }) {
  return (
    <tr className="hover:bg-hover">
      <NameCell
        link={databaseLink(project, database)}
        title={database.name}
        icon={
          <DatabaseIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
        }
      >
        {storeTitle(database)}
      </NameCell>
      <td className="px-3 py-3">
        <DatabaseState database={database} />
      </td>
      <DomainCell hosts={[]} />
    </tr>
  )
}
