import type { Schemas } from "@/api/client"
import { useQuery } from "@tanstack/react-query"
import { Link, type LinkProps } from "@tanstack/react-router"
import { useMemo } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import CubeIcon from "~icons/ph/cube"
import DatabaseIcon from "~icons/ph/database"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GearSixIcon from "~icons/ph/gear-six"
import HardDrivesIcon from "~icons/ph/hard-drives"
import PlusIcon from "~icons/ph/plus"
import SquaresFourIcon from "~icons/ph/squares-four"
import StackIcon from "~icons/ph/stack"

import { databasesQuery, objectStorageQuery, projectQuery, withoutOwnedJobs } from "@/api/queries"
import { useAddChoices } from "@/components/add/menu"
import { GateTip } from "@/components/gate"
import { ServiceIcon } from "@/components/service-icon"
import { DockToggle } from "@/components/shell/dock-slot"
import { GroupButton } from "@/components/shell/service-groups"
import { ContextMenu } from "@/components/shell/user-menu"
import { ProjectGlyph } from "@/components/shell/project-glyph"
import { SearchRow } from "@/components/shell/search-row"
import { ProjectSwitcher } from "@/components/shell/switchers"
import { StatusDot, StatusPill, useStatusWord } from "@/components/status"
import { useI18n, useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { formatAgo } from "@/lib/format"
import type { Icon } from "@/lib/icon"
import { addressOf, objectKey } from "@/lib/objects"
import {
  databaseKind,
  databaseLink,
  objectStorageLink,
  serviceLink,
  usePlace,
  type ProjectEntry,
} from "@/lib/place"
import { useProjectSummary } from "@/lib/project-name"
import { settingsNav } from "@/components/shell/project-settings-nav"
import { remembered } from "@/lib/stores"
import { withoutDatabases } from "@/model/database-parts"
import { dbWord, type Database } from "@/model/databases"
import { projectTitle } from "@/model/project"
import {
  apiGroup,
  groupListed,
  ownerCreatedAt,
  ownerName,
  projectRoots,
  rootHealth,
  type Entry,
  type Listed,
  type ListedGroup,
  type Owner,
} from "@/model/owners"
import {
  serviceTitle,
  serviceId,
  statusOf,
  type Health,
  type Project,
  type Service,
} from "@/model/service"
import { storeTitle } from "@/model/rename"
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarItem,
  SidebarMenu,
  SidebarSection,
} from "@zeabur-oss/design-system/components/sidebar"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type PageEntry = { entry: ProjectEntry; to: string; icon: Icon }

const pages: PageEntry[] = [
  { entry: "overview", to: "/projects/$project", icon: SquaresFourIcon },
  { entry: "changes", to: "/projects/$project/changes", icon: ClockCounterClockwiseIcon },
  { entry: "settings", to: "/projects/$project/settings", icon: GearSixIcon },
]

/** A project being deleted has no settings to change. */
const pagesOf = (summary?: Schemas.ProjectSummary) =>
  summary?.deleting ? pages.filter((page) => page.entry !== "settings") : pages

const advancedSection = remembered("zeabur.column.advanced", false)

/** Past this many services only the groups with a problem start open. */
const OPEN_ALL = 12

export function ProjectSidebar({ project }: { project: string }) {
  const place = usePlace()
  if (place.entry === "settings") return <SettingsSidebar project={project} />
  return <ProjectNav project={project} />
}

function SettingsSidebar({ project }: { project: string }) {
  const t = useT()
  const { parts, current } = settingsNav.useValue()
  return (
    <Sidebar aria-label={t("projectSettings.title")}>
      <SidebarItem
        render={
          <Link
            to="/projects/$project"
            params={{ project }}
            activeOptions={{ exact: true, includeSearch: false }}
          />
        }
        icon={<ArrowLeftIcon aria-hidden="true" />}
      >
        {t("projectSettings.back")}
      </SidebarItem>
      <h2 className="shrink-0 truncate px-2 type-name">{t("projectSettings.title")}</h2>
      <SidebarContent>
        <SidebarGroup>
          {parts.map((id) => (
            <SidebarItem
              key={id}
              render={<a href={`#${id}`} />}
              current={current === id}
              aria-current={current === id ? "location" : undefined}
            >
              {t(`projectPart.${id}`)}
            </SidebarItem>
          ))}
        </SidebarGroup>
      </SidebarContent>
      <SidebarFooter>
        <DockToggle />
        <ContextMenu />
      </SidebarFooter>
    </Sidebar>
  )
}

function ProjectNav({ project }: { project: string }) {
  const t = useT()
  const place = usePlace()
  // Owned Jobs included: the sidebar folds them under their owners.
  const view = useQuery({ ...projectQuery(project), select: undefined })
  const data = useMemo(() => view.data && withoutDatabases(view.data), [view.data])
  const summary = useProjectSummary(project)
  const advancedOpen = advancedSection.useValue()
  const advancedHolds = place.entry === "objects"

  const pageRow = ({ entry, to, icon: EntryIcon }: PageEntry) => (
    <SidebarItem
      key={entry}
      render={
        <Link to={to} params={{ project }} activeOptions={{ exact: true, includeSearch: false }} />
      }
      icon={<EntryIcon aria-hidden="true" />}
      current={place.entry === entry}
    >
      {t(`project.entry.${entry}`)}
    </SidebarItem>
  )

  return (
    <Sidebar aria-label={t("project.sections")}>
      <SidebarItem
        render={<Link to="/projects" activeOptions={{ exact: true, includeSearch: false }} />}
        icon={<ArrowLeftIcon aria-hidden="true" />}
      >
        {t("shell.projects")}
      </SidebarItem>
      <div className="flex shrink-0 flex-col gap-1 px-2">
        <div className="flex min-w-0 items-center gap-2">
          {summary?.icon ? <ProjectGlyph icon={summary.icon} className="size-5" /> : null}
          <Link
            to="/projects/$project"
            params={{ project }}
            activeOptions={{ exact: true, includeSearch: false }}
            className="min-w-0 flex-1 truncate type-name outline-none"
            translate="no"
            title={summary?.displayName ? project : undefined}
          >
            {projectTitle(summary, project)}
          </Link>
          <ProjectSwitcher current={project} />
        </div>
        {summary?.description ? (
          <p className="truncate text-xs text-tertiary" title={summary.description}>
            {summary.description}
          </p>
        ) : null}
      </div>
      <SearchRow />
      <SidebarContent>
        <SidebarGroup>{pagesOf(summary).map(pageRow)}</SidebarGroup>
        <SidebarSection
          title={t("column.label")}
          action={<ServicesActions project={project} data={data} />}
        >
          <CreateServiceRow project={project} />
          <ServicesBody project={project} data={data} pending={view.isPending} />
        </SidebarSection>
        <SidebarSection
          title={t("column.advanced")}
          open={advancedOpen || advancedHolds}
          // Held open by the page shown, a click is not a choice to remember.
          onOpenChange={(open) => {
            if (!advancedHolds) advancedSection.set(open)
          }}
        >
          {pageRow({
            entry: "objects",
            to: "/projects/$project/objects",
            icon: CubeIcon,
          })}
          {data && data.resources.length > 0 ? (
            <OtherObjects project={project} data={data} />
          ) : null}
        </SidebarSection>
      </SidebarContent>
      <SidebarFooter>
        <DockToggle />
        <ContextMenu />
      </SidebarFooter>
    </Sidebar>
  )
}

/** The Services section: services and databases, then the object stores. */
function ServicesBody({
  project,
  data,
  pending,
}: {
  project: string
  data?: Project
  pending: boolean
}) {
  if (pending)
    return (
      <div className="flex flex-col gap-1.5">
        {Array.from({ length: 4 }, (_, i) => (
          <Skeleton key={i} className="h-8 w-full" />
        ))}
      </div>
    )
  return (
    <>
      <Services project={project} data={data} />
      <ObjectStores project={project} />
    </>
  )
}

function ServicesActions({ project, data }: { project: string; data?: Project }) {
  if (useProjectSummary(project)?.deleting || !data?.services.length) return null
  return <GroupButton project={project} services={withoutOwnedJobs(data).services} />
}

function CreateServiceRow({ project }: { project: string }) {
  const t = useT()
  const place = usePlace()
  const choices = useAddChoices(project)
  const deleting = useProjectSummary(project)?.deleting
  const label = t("project.entry.create")
  if (deleting) return null
  if (choices?.none)
    return (
      <GateTip gate={choices.gates.image} className="w-full">
        <SidebarItem icon={<PlusIcon aria-hidden="true" />}>{label}</SidebarItem>
      </GateTip>
    )
  return (
    <SidebarItem
      render={<Link to="/projects/$project/create" params={{ project }} />}
      icon={<PlusIcon aria-hidden="true" className="text-(--violet-accent)" />}
      current={place.entry === "create"}
    >
      <span className="text-main">{label}</span>
    </SidebarItem>
  )
}

const attention = (health: Health) => health === "fail" || health === "warn"

const health = ({ root, database }: Listed) =>
  database ? database.status.health : rootHealth(root)

// The databases are read on their own: a person may list them when the project document is
// refused.
function Services({ project, data }: { project: string; data?: Project }) {
  const t = useT()
  const databases = useQuery(databasesQuery(project)).data?.items ?? []
  const roots = data ? projectRoots(data.services, data.owners ?? []) : []
  const groups = groupListed(roots, databases)
  if (groups.length > 0)
    return (
      <ServiceGroups
        project={project}
        groups={groups}
        many={roots.length + databases.length > OPEN_ALL}
      />
    )
  return data ? <p className="px-2 py-1 text-xs text-tertiary">{t("project.noServices")}</p> : null
}

function ServiceGroups({
  project,
  groups,
  many,
}: {
  project: string
  groups: ListedGroup[]
  many: boolean
}) {
  const t = useT()
  const place = usePlace()
  const isCurrent = (service: Service) => !place.entry && place.service === serviceId(service)
  const isDatabase = (database: Database) =>
    place.database === `${databaseKind(database)}/${database.name}`
  const holds = ({ root, database }: Listed) =>
    database
      ? isDatabase(database)
      : root.owner
        ? root.entries.some((e) => isCurrent(e.service))
        : isCurrent(root.lead)
  const node = ({ root, database }: Listed, child: boolean) =>
    database ? (
      <StoreItem
        key={`database:${databaseKind(database)}/${database.name}`}
        link={databaseLink(project, database)}
        icon={DatabaseIcon}
        current={isDatabase(database)}
        status={database.status}
        name={storeTitle(database)}
        child={child}
      />
    ) : root.owner ? (
      <OwnerRoot
        key={root.owner.id}
        project={project}
        owner={root.owner}
        entries={root.entries}
        child={child}
        isCurrent={isCurrent}
      />
    ) : (
      <ServiceRow
        key={serviceId(root.lead)}
        project={project}
        service={root.lead}
        child={child}
        current={isCurrent(root.lead)}
      />
    )
  if (groups.length === 1 && !groups[0]?.name)
    return <>{groups[0].items.map((item) => node(item, false))}</>
  return (
    <>
      {groups.map((group) => {
        const trouble = group.items.filter((item) => attention(health(item)))
        const failing = trouble.filter((item) => health(item) === "fail").length
        const active = group.items.some(holds)
        const label = group.name ? (
          <span translate="no">{group.name}</span>
        ) : (
          <span>{t("project.ungrouped")}</span>
        )
        return (
          <SidebarMenu
            key={group.key}
            icon={<FolderSimpleIcon aria-hidden="true" />}
            label={label}
            badge={
              <span className="flex shrink-0 items-center gap-1.5 type-nano text-tertiary">
                {group.items.length}
                {trouble.length > 0 ? (
                  <span className="flex items-center gap-1">
                    <StatusDot health={failing > 0 ? "fail" : "warn"} />
                    {trouble.length}
                    <span className="sr-only">
                      {failing > 0
                        ? t("overview.failingCount", failing)
                        : t("overview.degradedCount", trouble.length)}
                    </span>
                  </span>
                ) : null}
              </span>
            }
            active={active}
            defaultOpen={!many || trouble.length > 0 || active}
          >
            {group.items.map((item) => node(item, true))}
          </SidebarMenu>
        )
      })}
    </>
  )
}

const healthWord = (t: Translate, health: Health) =>
  ({
    fail: t("status.failed"),
    warn: t("status.degraded"),
    progress: t("home.inProgress"),
    ok: t("overview.healthy"),
    idle: t("status.unknown"),
  })[health]

function HealthDot({ health }: { health: Health }) {
  const t = useT()
  const word = healthWord(t, health)
  return (
    <Tooltip content={word}>
      <span className="relative flex size-4 items-center justify-center">
        <StatusDot health={health} />
        <span className="sr-only">{word}</span>
      </span>
    </Tooltip>
  )
}

/** The kind and name; the tooltip says it as kubectl does, with the API group. */
function OwnerLabel({ owner }: { owner: Owner }) {
  const t = useT()
  return (
    <Tooltip content={`${owner.kind}.${apiGroup(owner)}/${ownerName(owner)}`}>
      <span translate="no">
        {kindName(t, owner.kind)} {ownerName(owner)}
      </span>
    </Tooltip>
  )
}

/** An object of another kind at the top of a chain, with the workloads under it. */
function OwnerRoot({
  project,
  owner,
  entries,
  child,
  isCurrent,
}: {
  project: string
  owner: Owner
  entries: Entry[]
  child: boolean
  isCurrent: (service: Service) => boolean
}) {
  const t = useT()
  const place = usePlace()
  const only = entries.length === 1 ? entries[0] : undefined
  if (only)
    return (
      <SidebarItem
        tone={child ? "child" : "default"}
        render={
          <Link
            {...serviceLink(project, only.service, {
              tab: place.entry ? undefined : place.tab,
            })}
            activeOptions={{ exact: true, includeSearch: false }}
          />
        }
        icon={<CubeIcon aria-hidden="true" />}
        current={isCurrent(only.service)}
        trailing={<HealthDot health={owner.rollup} />}
      >
        <OwnerLabel owner={owner} />
      </SidebarItem>
    )
  const active = entries.some((entry) => isCurrent(entry.service))
  const menu = (
    <SidebarMenu
      icon={<CubeIcon aria-hidden="true" />}
      label={<OwnerLabel owner={owner} />}
      badge={
        <span className="flex shrink-0 items-center">
          <StatusDot health={owner.rollup} />
          <span className="sr-only">{healthWord(t, owner.rollup)}</span>
        </span>
      }
      active={active}
      defaultOpen={active || attention(owner.rollup)}
    >
      {entries.map((entry) =>
        entry.run ? (
          <RunRow
            key={serviceId(entry.service)}
            project={project}
            entry={entry}
            run={entry.run}
            current={isCurrent(entry.service)}
          />
        ) : (
          <ServiceRow
            key={serviceId(entry.service)}
            project={project}
            service={entry.service}
            child
            current={isCurrent(entry.service)}
          />
        ),
      )}
    </SidebarMenu>
  )
  // Inside a role group the menu sits one rail further in, its icon over the rows' icons.
  return child ? <div className="pl-4">{menu}</div> : menu
}

/** A workload and the owner whose only workload it is, as one row: the owner's kind and age. */
function RunRow({
  project,
  entry,
  run,
  current,
}: {
  project: string
  entry: Entry
  run: Owner
  current: boolean
}) {
  const t = useT()
  const { locale } = useI18n()
  const place = usePlace()
  const created = ownerCreatedAt(run)
  return (
    <SidebarItem
      tone="child"
      render={
        <Link
          {...serviceLink(project, entry.service, {
            tab: place.entry ? undefined : place.tab,
          })}
          activeOptions={{ exact: true, includeSearch: false }}
        />
      }
      icon={<ServiceIcon service={entry.service} size="sm" className="text-current" />}
      current={current}
      trailing={<HealthDot health={run.rollup} />}
    >
      <Tooltip content={ownerName(run)}>
        <span className={entry.older ? "text-tertiary" : undefined}>
          <span translate="no">{kindName(t, run.kind)}</span>
          {created ? ` ${formatAgo(created, locale)}` : null}
        </span>
      </Tooltip>
    </SidebarItem>
  )
}

function ServiceRow({
  project,
  service,
  child,
  current,
}: {
  project: string
  service: Service
  child: boolean
  current: boolean
}) {
  const place = usePlace()
  const word = useStatusWord()
  const status = statusOf(service)
  return (
    <SidebarItem
      tone={child ? "child" : "default"}
      render={
        <Link
          {...serviceLink(project, service, {
            tab: place.entry ? undefined : place.tab,
          })}
          activeOptions={{ exact: true, includeSearch: false }}
        />
      }
      icon={<ServiceIcon service={service} size="sm" className="text-current" />}
      current={current}
      trailing={
        <Tooltip content={word(status)}>
          <span className="relative flex size-4 items-center justify-center">
            <StatusDot health={status.health} />
            <span className="sr-only">{word(status)}</span>
          </span>
        </Tooltip>
      }
    >
      <span title={service.name} translate="no">
        {serviceTitle(service)}
      </span>
    </SidebarItem>
  )
}

/** The object stores, after the services and databases under the same heading. */
function ObjectStores({ project }: { project: string }) {
  const place = usePlace()
  const items = useQuery(objectStorageQuery(project)).data?.items ?? []
  return items.map((store) => (
    <StoreItem
      key={store.name}
      link={objectStorageLink(project, store)}
      icon={HardDrivesIcon}
      current={place.objectStorage === store.name}
      status={store.status}
      name={storeTitle(store)}
    />
  ))
}

function StoreItem({
  link,
  icon: ItemIcon,
  current,
  status,
  name,
  child = false,
}: {
  link: LinkProps
  icon: Icon
  current: boolean
  status: Schemas.ServiceStatus
  name: string
  child?: boolean
}) {
  const t = useT()
  const word = t(dbWord(status))
  return (
    <SidebarItem
      tone={child ? "child" : "default"}
      render={<Link {...link} activeOptions={{ exact: true, includeSearch: false }} />}
      icon={<ItemIcon aria-hidden="true" />}
      current={current}
      trailing={
        <Tooltip content={word}>
          <span className="relative flex size-4 items-center justify-center">
            <StatusDot health={status.health} />
            <span className="sr-only">{word}</span>
          </span>
        </Tooltip>
      }
    >
      <span translate="no">{name}</span>
    </SidebarItem>
  )
}

function OtherObjects({ project, data }: { project: string; data: Project }) {
  const t = useT()
  const unused = data.resources.filter((r) => r.attribution.ownership === "orphan").length
  return (
    <SidebarMenu
      icon={<StackIcon aria-hidden="true" />}
      label={t("column.other")}
      badge={
        <span className="flex shrink-0 items-center gap-1.5 type-nano text-tertiary">
          {data.resources.length}
          {unused > 0 ? (
            <span title={t("resource.unusedCount", unused)} className="flex">
              <StatusDot health="warn" />
              <span className="sr-only">{t("resource.unusedCount", unused)}</span>
            </span>
          ) : null}
        </span>
      }
    >
      {data.resources.map((r) => (
        <SidebarItem
          key={`${r.kind}/${r.name}`}
          tone="child"
          render={
            <Link
              to="/projects/$project/objects"
              params={{ project }}
              search={{ object: objectKeyOf(r.kind, r.name) }}
              // The rows share one path and differ by `?object=`; the page may also have `?q`.
              activeOptions={{ exact: false }}
            />
          }
          trailing={
            r.attribution.ownership === "orphan" ? (
              <StatusPill health="warn" size="sm" dot={false}>
                {t("resource.unused")}
              </StatusPill>
            ) : (
              <span>{kindName(t, r.kind)}</span>
            )
          }
        >
          <span translate="no">{r.name}</span>
        </SidebarItem>
      ))}
    </SidebarMenu>
  )
}

function objectKeyOf(kind: string, name: string): string | undefined {
  const address = addressOf(kind, name)
  return address ? objectKey(address) : undefined
}
