import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import ListBulletsIcon from "~icons/ph/list-bullets"
import SquaresFourIcon from "~icons/ph/squares-four"

import type { Schemas } from "@/api/client"
import { projectsUsageQuery } from "@/api/queries"
import { OpenComponentButton } from "@/components/component-installs"
import { NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { ColumnNames, Sheet } from "@/components/section"
import { ProjectGlyph } from "@/components/shell/project-glyph"
import { StatusDot } from "@/components/status"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import {
  listItems,
  loadedValue,
  providerState,
  unreadError,
  type ProviderState,
} from "@/lib/status"
import { projectsAsList } from "@/lib/stores"
import { cn } from "@/lib/utils"
import {
  compareProjects,
  domainsIn,
  matchesProject,
  projectState,
  projectTitle,
  type ProjectOrder,
  type ProjectState,
  type UseByProject,
} from "@/model/project"
import type { ProjectsSearch } from "@/routes/search"
import {
  SegmentedBar,
  USAGE_COLOR_NORMAL,
} from "@zeabur-oss/design-system/components/segmented-bar"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tabs, TabsList, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type ProjectItem = Schemas.ProjectSummary
type Resource = "cpu" | "memory"

/** What projects use now. Without `use` it is still being read. */
export interface Usage {
  use?: UseByProject
  /** What the cluster has. */
  total?: Schemas.Resources | null
}

const amountOf = (resources: Schemas.Resources, resource: Resource) =>
  resource === "cpu" ? resources.cpuMillicores : resources.memoryBytes

function useAmounts() {
  const t = useT()
  const { cpu, cores, memory, share } = useQuantityFormat()
  return {
    used: (resource: Resource, value: number) => (resource === "cpu" ? cpu(value) : memory(value)),
    whole: (resource: Resource, value: number) =>
      resource === "cpu" ? t("usage.cores", cores(value)) : memory(value),
    share,
  }
}

const plainStates = {
  deleting: "project.deleting",
  unread: "projects.notRead",
  partial: "projects.partlyRead",
  empty: "home.noServices",
  running: "projects.running",
  paused: "status.paused",
} as const

const stateWords = (t: Translate, state: ProjectState): string =>
  "count" in state
    ? t(`projects.${state.word}`, state.count, state.service)
    : t(plainStates[state.word])

function State({ project }: { project: ProjectItem }) {
  const t = useT()
  const state = projectState(project)
  if (!state) return "—"
  const words = stateWords(t, state)
  return (
    <span className="flex min-w-0 items-center gap-2">
      <StatusDot health={state.health} />
      <span className="min-w-0 truncate" title={words}>
        {words}
      </span>
    </span>
  )
}

function LastChange({ project }: { project: ProjectItem }) {
  const { locale } = useI18n()
  const at = loadedValue(project.workloads)?.changedAt
  if (!at) return "—"
  return (
    <time dateTime={at} className="whitespace-nowrap">
      {formatAgo(at, locale)}
    </time>
  )
}

/** The project's main address, which opens the site rather than the project. */
function Address({ domain }: { domain: Schemas.ProjectDomain }) {
  const t = useT()
  return (
    <a
      href={domain.url}
      target="_blank"
      rel="noreferrer noopener"
      className="relative z-1 inline-flex max-w-full items-center gap-1 self-start rounded hover:text-main hover:underline"
      title={domain.host}
    >
      <span className="min-w-0 truncate" translate="no">
        {domain.host}
      </span>
      <ArrowSquareOutIcon className="size-3 shrink-0" aria-hidden="true" />
      <span className="sr-only">{t("common.newTab")}</span>
    </a>
  )
}

/** The project's icon, or the first letter of its name when it has none. */
export function Tile({ project }: { project: ProjectItem }) {
  const [first = ""] = projectTitle(project, project.name)
  return (
    <span className="flex size-9 shrink-0 items-center justify-center rounded-lg border border-v2-border bg-v2-surface-hover text-sm font-medium text-main">
      {project.icon ? (
        <ProjectGlyph icon={project.icon} className="text-main" />
      ) : (
        <span aria-hidden="true">{first.toLocaleUpperCase()}</span>
      )}
    </span>
  )
}

/** What the project is. The link on its name covers the whole card or row. */
function Identity({ project }: { project: ProjectItem }) {
  const t = useT()
  const [domain] = domainsIn(project)
  const workloads = loadedValue(project.workloads)
  const services = workloads?.health.services
  return (
    <div className="flex min-w-0 items-center gap-3">
      <Tile project={project} />
      <div className="flex min-w-0 flex-1 flex-col type-meta text-secondary">
        <Link
          to="/projects/$project"
          params={{ project: project.name }}
          className="truncate text-sm font-medium text-main outline-none after:absolute after:inset-0 after:rounded-xl focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
          translate="no"
        >
          {projectTitle(project, project.name)}
        </Link>
        {domain ? <Address domain={domain} /> : null}
        {unreadError(workloads?.domains) ? <span>{t("projects.domainsNotRead")}</span> : null}
        {project.description ? (
          <span className="truncate" title={project.description}>
            {project.description}
          </span>
        ) : domain || !services ? null : (
          <span>{t("problems.services", services)}</span>
        )}
      </div>
    </div>
  )
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 items-center justify-between gap-4">
      <dt className="shrink-0 text-secondary">{label}</dt>
      <dd className="min-w-0 text-main">{children}</dd>
    </div>
  )
}

export function Amount({
  project,
  resource,
  usage,
}: {
  project: ProjectItem
  resource: Resource
  usage: Usage
}) {
  const amounts = useAmounts()
  if (!usage.use) return <Skeleton className="ml-auto h-4 w-14" />
  const used = usage.use.get(project.name)
  return used ? amounts.used(resource, amountOf(used, resource)) : "—"
}

const ShareBar = ({ share = 0 }: { share?: number }) => (
  <SegmentedBar value={share} parts={[{ value: share, color: USAGE_COLOR_NORMAL }]} segments={24} />
)

/** How much of the cluster the project uses. The bar opens the project, as the card around it
 * does, so the share is there for a keyboard and a screen reader too. */
function UseBar({
  project,
  resource,
  value,
  whole,
}: {
  project: ProjectItem
  resource: Resource
  value: number
  whole: number
}) {
  const t = useT()
  const amounts = useAmounts()
  const used = amounts.used(resource, value)
  const all = amounts.whole(resource, whole)
  const share = amounts.share(value / whole)
  return (
    <Tooltip
      content={
        <span className="flex flex-col tabular-nums">
          <span>
            {used} / {all}
          </span>
          <span>{t("projects.ofCluster", share)}</span>
        </span>
      }
    >
      <Link
        to="/projects/$project"
        params={{ project: project.name }}
        aria-label={t("projects.useOf", t(`cluster.${resource}`), used, all, share)}
        className="relative z-1 flex h-5 min-w-0 flex-1 items-center rounded"
      >
        <ShareBar share={value / whole} />
      </Link>
    </Tooltip>
  )
}

/** One resource's bar and amount. A project without a sample has no amount, not zero; without
 * the cluster's total there is no bar. */
function UseFact({
  project,
  resource,
  usage,
}: {
  project: ProjectItem
  resource: Resource
  usage: Usage
}) {
  const t = useT()
  const used = usage.use?.get(project.name)
  const whole = usage.total ? amountOf(usage.total, resource) : 0
  return (
    <div className="flex min-w-0 items-center gap-3">
      <dt className="w-14 shrink-0 text-secondary">{t(`cluster.${resource}`)}</dt>
      <dd className="flex min-w-0 flex-1 items-center justify-end gap-3">
        {whole === 0 ? null : used ? (
          <UseBar
            project={project}
            resource={resource}
            value={amountOf(used, resource)}
            whole={whole}
          />
        ) : (
          <span className="min-w-0 flex-1">
            <ShareBar />
          </span>
        )}
        <span className="min-w-18 shrink-0 text-right whitespace-nowrap text-main tabular-nums">
          <Amount project={project} resource={resource} usage={usage} />
        </span>
      </dd>
    </div>
  )
}

function ProjectCard({
  project,
  usage,
  recent,
}: {
  project: ProjectItem
  usage?: Usage
  recent: boolean
}) {
  const t = useT()
  return (
    <div
      className={cn(
        "relative flex h-full min-w-0 flex-col justify-between gap-5 border-v2-border bg-card p-4 transition-colors",
        recent
          ? "border-r border-b hover:bg-table-row-hover"
          : "rounded-xl border hover:border-foreground/25",
      )}
    >
      <Identity project={project} />
      <dl className="flex flex-col gap-2.5 type-body">
        <Fact label={t("projects.state")}>
          <State project={project} />
        </Fact>
        <Fact label={t("projects.lastChange")}>
          <LastChange project={project} />
        </Fact>
        {usage ? (
          <>
            <UseFact project={project} resource="cpu" usage={usage} />
            <UseFact project={project} resource="memory" usage={usage} />
          </>
        ) : null}
      </dl>
    </div>
  )
}

/** The most cards `recent` shows. */
export const RECENT = 4

/** One card for each project, in the order given. `recent`: the first three, or four where the
 * cards stand in two columns. */
export function ProjectCards({
  projects,
  label,
  usage,
  recent = false,
}: {
  projects: readonly ProjectItem[]
  label: string
  /** Absent: the cards leave out CPU and memory. */
  usage?: Usage
  recent?: boolean
}) {
  return (
    <div className={cn("@container", recent && "overflow-hidden")}>
      <ul
        aria-label={label}
        className={cn(
          "grid grid-cols-1 @xl:grid-cols-2 @4xl:grid-cols-3",
          recent ? "-mr-px -mb-px" : "gap-4",
        )}
      >
        {(recent ? projects.slice(0, RECENT) : projects).map((project) => (
          <li
            key={project.name}
            className={cn("min-w-0", recent && "nth-4:hidden nth-4:@xl:block nth-4:@4xl:hidden")}
          >
            <ProjectCard project={project} usage={usage} recent={recent} />
          </li>
        ))}
      </ul>
    </div>
  )
}

function ProjectRow({ project, usage }: { project: ProjectItem; usage?: Usage }) {
  const t = useT()
  return (
    <li
      className={cn(
        "relative grid grid-cols-project-phone items-center gap-x-2 gap-y-2 px-4 py-3 type-body hover:bg-v2-surface-hover @2xl:gap-x-6",
        usage ? "@2xl:grid-cols-project" : "@2xl:grid-cols-project-plain",
      )}
    >
      <div className="col-span-3 min-w-0 @2xl:col-span-1">
        <Identity project={project} />
      </div>
      <State project={project} />
      {usage ? (
        <>
          {(["cpu", "memory"] as const).map((resource) => (
            <span key={resource} className="text-right whitespace-nowrap tabular-nums">
              <span className="sr-only">{t(`cluster.${resource}`)} </span>
              <Amount project={project} resource={resource} usage={usage} />
            </span>
          ))}
        </>
      ) : null}
      <span
        className={cn(
          "text-right text-secondary",
          usage ? "@max-2xl:hidden" : "@max-2xl:col-span-2",
        )}
      >
        <LastChange project={project} />
      </span>
    </li>
  )
}

function ProjectRows({
  projects,
  label,
  usage,
}: {
  projects: readonly ProjectItem[]
  label: string
  usage?: Usage
}) {
  const t = useT()
  return (
    <Sheet>
      <ColumnNames
        className={cn(
          "hidden px-4 @2xl:grid",
          usage ? "@2xl:grid-cols-project" : "@2xl:grid-cols-project-plain",
        )}
      >
        <span>{t("projects.columnName")}</span>
        <span>{t("projects.state")}</span>
        {usage ? (
          <>
            <span className="text-right">{t("cluster.cpu")}</span>
            <span className="text-right">{t("cluster.memory")}</span>
          </>
        ) : null}
        <span className="text-right">{t("projects.lastChange")}</span>
      </ColumnNames>
      <ul aria-label={label} className="divide-y divide-v2-border">
        {projects.map((project) => (
          <ProjectRow key={project.name} project={project} usage={usage} />
        ))}
      </ul>
    </Sheet>
  )
}

function ProjectViewSwitch() {
  const t = useT()
  const list = projectsAsList.useValue()
  return (
    <Tabs value={list ? "list" : "grid"} onValueChange={(v) => projectsAsList.set(v === "list")}>
      <TabsList aria-label={t("projects.view")}>
        <TabsTrigger value="grid" aria-label={t("projects.viewGrid")}>
          <SquaresFourIcon aria-hidden="true" />
        </TabsTrigger>
        <TabsTrigger value="list" aria-label={t("projects.viewList")}>
          <ListBulletsIcon aria-hidden="true" />
        </TabsTrigger>
      </TabsList>
    </Tabs>
  )
}

/** Why the projects show no CPU and memory, unless the person may not read them. */
function UsageNote({ state }: { state: ProviderState }) {
  const t = useT()
  if (state === "refused") return null
  return (
    <p className="flex flex-wrap items-center gap-x-3 gap-y-1 type-body text-secondary">
      {state === "not-installed" ? t("cluster.noMetrics") : t("cluster.metricsUnavailable")}
      {state === "not-installed" ? (
        <OpenComponentButton id="metrics-server" className="text-main hover:underline">
          {t("usage.install")}
        </OpenComponentButton>
      ) : null}
    </p>
  )
}

/** The use to show, absent when it could not be read, with why. */
export function useProjectsUsage(): { usage?: Usage; unread?: ProviderState } {
  const { data, isPending } = useQuery(projectsUsageQuery)
  const items = listItems(data?.namespaces)
  if (!items && !isPending)
    return { unread: data ? providerState(unreadError(data.namespaces)) : "failed" }
  const use = items && new Map(items.map((item) => [item.namespace, item]))
  return { usage: { use, total: data?.total } }
}

function OrderChoice({
  order,
  measured,
  onChange,
}: {
  order: ProjectOrder
  measured: boolean
  onChange: (order: ProjectOrder) => void
}) {
  const t = useT()
  const orders: ProjectOrder[] = [
    "attention",
    "changed",
    ...(measured ? (["memory", "cpu"] as const) : []),
    "name",
  ]
  return (
    <Select
      value={order}
      onValueChange={onChange}
      aria-label={t("projects.sort")}
      className="max-sm:flex-1"
      items={orders.map((value) => ({ value, label: t(`projects.order.${value}`) }))}
    />
  )
}

/** Every project with a search, an order and a choice of view; `/` focuses the search. The search
 * and the order are the page's (`?q`, `?sort`). */
export function ProjectCollection({
  projects,
  label,
  search,
  onSearch,
}: {
  projects: ProjectItem[]
  label: string
  search: ProjectsSearch
  onSearch: (patch: ProjectsSearch) => void
}) {
  const t = useT()
  const list = projectsAsList.useValue()
  const [query, setQuery] = useState(search.q ?? "")
  const { usage, unread } = useProjectsUsage()
  const asked = search.sort ?? "attention"
  const order = !usage && (asked === "cpu" || asked === "memory") ? "attention" : asked
  const needle = query.trim().toLowerCase()
  const shown = projects
    .filter((project) => matchesProject(project, needle))
    .toSorted((a, b) => compareProjects(a, b, order, usage?.use))
  const onFilter = (text: string) => {
    setQuery(text)
    onSearch({ q: text || undefined })
  }
  return (
    <div className="@container flex w-full flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="w-full sm:w-72">
          <FilterField value={query} onChange={onFilter} label={t("projects.filter")} slash wide />
        </div>
        <div className="flex min-w-0 items-center gap-2 max-sm:w-full">
          <OrderChoice
            order={order}
            measured={usage !== undefined}
            onChange={(next) => onSearch({ sort: next === "attention" ? undefined : next })}
          />
          <ProjectViewSwitch />
        </div>
      </div>
      {unread ? <UsageNote state={unread} /> : null}
      {shown.length === 0 ? (
        <NothingFound title={t("projects.noMatch", query.trim())} onClear={() => onFilter("")} />
      ) : list ? (
        <ProjectRows projects={shown} label={label} usage={usage} />
      ) : (
        <ProjectCards projects={shown} label={label} usage={usage} />
      )}
    </div>
  )
}
