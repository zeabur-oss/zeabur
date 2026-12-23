import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpDownIcon from "~icons/ph/caret-up-down"
import CaretUpIcon from "~icons/ph/caret-up"
import ListBulletsIcon from "~icons/ph/list-bullets"
import SquaresFourIcon from "~icons/ph/squares-four"

import type { Schemas } from "@/api/client"
import { cached, projectQuery } from "@/api/queries"
import { FilterField } from "@/components/filter-field"
import { ColumnNames, Sheet } from "@/components/section"
import { ProjectGlyph } from "@/components/shell/project-glyph"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { useSeen } from "@/lib/in-view"
import type { ProjectSortKey, ProjectsSearch } from "@/routes/search"
import { projectsAsList } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { compareProjects, matchesProject, restartsIn } from "@/model/project"
import { domainsOf, hostUrl, type Domain, type Health, type Project } from "@/model/service"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tabs, TabsList, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

type ProjectItem = Schemas.ProjectSummary

/** Fewest labels (`shop.example.com` before `api.shop.example.com`), then shortest, then by name. */
function primaryDomain(document: Project): Domain | undefined {
  const labels = (host: string) => host.split(".").length
  return document.services
    .flatMap((service) => domainsOf(document, service))
    .toSorted(
      (a, b) =>
        labels(a.host) - labels(b.host) ||
        a.host.length - b.host.length ||
        a.host.localeCompare(b.host),
    )[0]
}

interface RowProps {
  project: ProjectItem
  document?: Project
  documentPending?: boolean
}

/** The project's name; its link covers the whole row or cell. */
function ProjectName({ project }: { project: ProjectItem }) {
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2.5">
      <ProjectGlyph icon={project.icon} />
      <Link
        to="/projects/$project"
        params={{ project: project.name }}
        className="min-w-0 truncate text-sm font-medium text-main outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
        translate="no"
      >
        {project.displayName ?? project.name}
      </Link>
    </span>
  )
}

const quiet = "type-meta text-secondary"

/** How many of the project's services are fine, or why that is not known. */
function ProjectHealth({ project }: { project: ProjectItem }) {
  const t = useT()
  const h = project.health
  if (project.deleting)
    return (
      <span className={cn("flex items-center gap-2", quiet)}>
        <StatusDot health="progress" />
        {t("project.deleting")}
      </span>
    )
  if (!project.services || !h)
    return <span className={quiet}>{project.read === "failed" ? t("projects.notRead") : "—"}</span>
  if (h.services === 0) return <span className={quiet}>{t("home.noServices")}</span>
  const health: Health =
    h.failing > 0 ? "fail" : h.warning > 0 ? "warn" : h.progressing > 0 ? "progress" : "ok"
  return (
    <span
      className={cn(
        "flex items-center gap-2 type-meta whitespace-nowrap tabular-nums",
        health === "ok" ? "text-secondary" : "text-main",
      )}
    >
      <StatusDot health={health} />
      {t("project.healthyOf", h.healthy, h.services)}
    </span>
  )
}

const NAMED = 3

/** Which services are not fine, else what the project says of itself. */
function ProjectNote({ project, className }: { project: ProjectItem; className?: string }) {
  const t = useT()
  const names = (health: Health) => {
    const found = (project.services ?? []).filter((s) => s.health === health).map((s) => s.name)
    if (found.length === 0) return ""
    const named = t("common.list", found.slice(0, NAMED))
    return found.length > NAMED ? `${named} ${t("attention.more", found.length - NAMED)}` : named
  }
  const failing = names("fail")
  const waiting = names("warn")
  const rolling = names("progress")
  const text =
    [
      failing ? t("projects.failing", failing) : "",
      waiting ? t("projects.notReady", waiting) : "",
      rolling ? t("projects.rolling", rolling) : "",
    ]
      .filter(Boolean)
      .join(t("common.sep")) || project.description
  if (!text) return null
  return (
    <span className={cn("block truncate", quiet, className)} title={text}>
      {text}
    </span>
  )
}

/** The project's main address, which opens the site rather than the project. */
function ProjectAddress({ document, documentPending }: Omit<RowProps, "project">) {
  const t = useT()
  const domain = document ? primaryDomain(document) : undefined
  if (domain)
    return (
      <a
        href={hostUrl(domain)}
        target="_blank"
        rel="noreferrer noopener"
        className="relative z-1 inline-flex max-w-full items-center gap-1 rounded type-meta text-secondary hover:text-main hover:underline"
        title={domain.host}
      >
        <span className="min-w-0 truncate" translate="no">
          {domain.host}
        </span>
        <ArrowSquareOutIcon className="size-3 shrink-0" aria-hidden="true" />
        <span className="sr-only">{t("common.newTab")}</span>
      </a>
    )
  if (documentPending) return <Skeleton className="h-4 w-28" />
  return <span className={quiet}>—</span>
}

function ProjectCell({ project, document, documentPending }: RowProps) {
  return (
    <div className="relative flex h-full min-w-0 flex-col gap-2 border-r border-b border-v2-border px-5 py-4 hover:bg-v2-surface-hover">
      <span className="flex min-w-0 items-center gap-3">
        <ProjectName project={project} />
        <ProjectHealth project={project} />
      </span>
      <span className="flex min-w-0 pl-6.5">
        <ProjectAddress document={document} documentPending={documentPending} />
      </span>
      <ProjectNote project={project} className="pl-6.5" />
    </div>
  )
}

function ProjectRow({ project, document, documentPending, bare }: RowProps & { bare: boolean }) {
  const t = useT()
  const restarts = restartsIn(project)
  return (
    <div className="relative grid min-h-13 grid-cols-project-phone items-center gap-x-6 gap-y-1 px-5 py-2.5 hover:bg-v2-surface-hover @2xl:grid-cols-project">
      <span className="flex min-w-0 flex-col gap-0.5">
        <ProjectName project={project} />
        {bare ? null : <ProjectNote project={project} className="pl-6.5" />}
      </span>
      <span className="flex min-w-0 @max-2xl:col-span-2 @max-2xl:row-start-2 @max-2xl:pl-6.5">
        <ProjectAddress document={document} documentPending={documentPending} />
      </span>
      <span className="flex min-w-0 items-center gap-3 @max-2xl:col-start-2 @max-2xl:row-start-1">
        <span className="@2xl:min-w-24">
          <ProjectHealth project={project} />
        </span>
        {restarts ? (
          <span className={cn("truncate @max-2xl:hidden", quiet)}>
            {t("pod.restarts", restarts)}
          </span>
        ) : null}
      </span>
    </div>
  )
}

function ListHeader({
  sort,
  descending,
  onSort,
}: {
  sort: ProjectSortKey
  descending: boolean
  onSort: (key: ProjectSortKey) => void
}) {
  const t = useT()
  const sortable = (key: ProjectSortKey, label: string) => {
    const active = sort === key
    const SortIcon = active ? (descending ? CaretUpIcon : CaretDownIcon) : CaretUpDownIcon
    return (
      <button
        type="button"
        onClick={() => onSort(key)}
        aria-pressed={active}
        className="inline-flex items-center gap-1 rounded hover:text-foreground"
      >
        {label}
        <SortIcon className={cn("size-3", !active && "opacity-40")} aria-hidden="true" />
      </button>
    )
  }
  return (
    <ColumnNames className="hidden @2xl:grid @2xl:grid-cols-project">
      <span className="flex">{sortable("name", t("projects.columnName"))}</span>
      <span>{t("table.domain")}</span>
      <span className="flex">{sortable("health", t("metric.services"))}</span>
    </ColumnNames>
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

/** A project's document, read once its row comes near the viewport: a page of many projects
 * reads only the ones a person can see. */
export function SeenProject({
  project,
  list,
  offline,
  children,
}: {
  project: ProjectItem
  list: boolean
  offline?: boolean
  /** Under the row, in place of its note. */
  children?: ReactNode
}) {
  const [ref, seen] = useSeen<HTMLLIElement>()
  const document = useQuery({
    ...projectQuery(project.name, { poll: false }),
    enabled: seen && !offline,
  })
  const props = {
    project,
    document: document.data,
    documentPending: seen && !offline && document.isPending,
  }
  return list ? (
    <li ref={ref}>
      <ProjectRow {...props} bare={children != null} />
      {children}
    </li>
  ) : (
    <li ref={ref} className="min-w-0">
      <ProjectCell {...props} />
    </li>
  )
}

/** Projects as cells of one sheet, in the order given. */
export function ProjectCells({
  projects,
  label,
  offline,
}: {
  projects: readonly ProjectItem[]
  label: string
  offline?: boolean
}) {
  return (
    <div className="@container">
      <Sheet>
        <ul
          aria-label={label}
          className={cn(
            "-mr-px -mb-px grid grid-cols-1",
            projects.length > 1 && "@2xl:grid-cols-2",
            projects.length > 2 && "@5xl:grid-cols-3",
          )}
        >
          {projects.map((project) => (
            <SeenProject key={project.name} project={project} list={false} offline={offline} />
          ))}
        </ul>
      </Sheet>
    </div>
  )
}

/** Every project with a filter and a choice of view; `/` focuses the filter. The filter and the
 * order are the page's search (`?q`, `?sort`, `?desc`). */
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
  const sort = search.sort ?? "health"
  const descending = search.desc === true
  const needle = query.trim().toLowerCase()
  // Domains match once a row's document has been read; names and descriptions always do.
  const hosts = (name: string) => {
    const document = cached(projectQuery(name))
    return document
      ? document.services.flatMap((s) => domainsOf(document, s).map((d) => d.host))
      : []
  }
  const shown = projects
    .filter((project) => matchesProject(project, needle ? hosts(project.name) : [], needle))
    .toSorted((a, b) => (list ? compareProjects(a, b, sort, descending) : 0))
  const onFilter = (text: string) => {
    setQuery(text)
    onSearch({ q: text || undefined })
  }
  const onSort = (key: ProjectSortKey) =>
    onSearch(
      key === sort
        ? { desc: descending ? undefined : true }
        : { sort: key === "health" ? undefined : key, desc: undefined },
    )
  return (
    <div className="@container flex w-full flex-col gap-3">
      <div className="flex items-center justify-between gap-3">
        <FilterField value={query} onChange={onFilter} label={t("projects.filter")} slash />
        <ProjectViewSwitch />
      </div>
      {shown.length === 0 ? (
        <Empty size="sm">
          <EmptyHeader>
            <EmptyMedia>
              <Illustration kind="no-results" seed="projects" />
            </EmptyMedia>
            <EmptyDescription>{t("projects.noMatch", query.trim())}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : list ? (
        <Sheet>
          <ListHeader sort={sort} descending={descending} onSort={onSort} />
          <ul aria-label={label} className="divide-y divide-v2-border">
            {shown.map((project) => (
              <SeenProject key={project.name} project={project} list />
            ))}
          </ul>
        </Sheet>
      ) : (
        <ProjectCells projects={shown} label={label} />
      )}
    </div>
  )
}
