import { isStatus, reading, toProblem, type Schemas } from "@/api/client"
import { useQuery } from "@tanstack/react-query"
import { Link, type LinkProps } from "@tanstack/react-router"
import { useMemo, useState } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import CubeIcon from "~icons/ph/cube"
import DatabaseIcon from "~icons/ph/database"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import HardDriveIcon from "~icons/ph/hard-drive"
import GearSixIcon from "~icons/ph/gear-six"
import HardDrivesIcon from "~icons/ph/hard-drives"
import PlusIcon from "~icons/ph/plus"
import SquaresFourIcon from "~icons/ph/squares-four"
import StackIcon from "~icons/ph/stack"

import { databasesQuery, objectStorageQuery, projectQuery, withoutOwnedJobs } from "@/api/queries"
import { useAddChoices } from "@/components/add/menu"
import { GateTip } from "@/components/gate"
import { ServiceMenus, useServiceMenu, useServiceMenus } from "@/components/service-menu"
import { Button } from "@zeabur-oss/design-system/components/button"
import DotsIcon from "~icons/ph/dots-three"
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
import { addressOf, objectKey, sameRef, workloadRef, type Ref } from "@/lib/objects"
import {
  databaseKind,
  databaseLink,
  objectStorageLink,
  serviceLink,
  usePlace,
  type ProjectEntry,
} from "@/lib/place"
import { useOutside, useProjectSummary } from "@/lib/project-name"
import { remembered } from "@/lib/stores"
import { withoutDatabases } from "@/model/database-parts"
import { databaseRef, dbWord, type Database } from "@/model/databases"
import { storeRef } from "@/model/object-storage"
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
import { Badge } from "@zeabur-oss/design-system/components/badge"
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
  { entry: "data", to: "/projects/$project/data", icon: HardDriveIcon },
  { entry: "changes", to: "/projects/$project/changes", icon: ClockCounterClockwiseIcon },
  { entry: "settings", to: "/projects/$project/settings", icon: GearSixIcon },
]

/** Whether it can be changed as a project: it is one, and it is not being deleted. */
function useIsProject(project: string) {
  const outside = useOutside(project)
  return !useProjectSummary(project)?.deleting && !outside
}

const advancedSection = remembered("zeabur.column.advanced", false)

/** A group with more services than this starts closed. */
const OPEN_GROUP = 10

export function ProjectSidebar({ project }: { project: string }) {
  const t = useT()
  const place = usePlace()
  // Owned Jobs included: the sidebar folds them under their owners.
  const view = useQuery({ ...projectQuery(project), select: undefined })
  const data = useMemo(() => view.data && withoutDatabases(view.data), [view.data])
  const summary = useProjectSummary(project)
  const isProject = useIsProject(project)
  const missing = isStatus(view.error, 404) && toProblem(view.error).type !== "about:blank"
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
          <ProjectName project={project} summary={summary} missing={missing} />
          <ProjectSwitcher current={project} />
        </div>
        <AboutProject project={project} />
      </div>
      <SearchRow />
      <SidebarContent>
        {!missing ? (
          <>
            <SidebarGroup>
              {pages.filter(({ entry }) => isProject || entry !== "settings").map(pageRow)}
            </SidebarGroup>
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
          </>
        ) : null}
      </SidebarContent>
      <SidebarFooter>
        <DockToggle />
        <ContextMenu />
      </SidebarFooter>
    </Sidebar>
  )
}

function AboutProject({ project }: { project: string }) {
  const t = useT()
  const outside = useOutside(project)
  const description = useProjectSummary(project)?.description
  return (
    <>
      {outside && !outside.system ? (
        <Badge variant="outline">{t("projects.notAdded")}</Badge>
      ) : null}
      {description ? (
        <p className="truncate text-xs text-tertiary" title={description}>
          {description}
        </p>
      ) : null}
    </>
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
  const isProject = useIsProject(project)
  const label = t("project.entry.create")
  if (!isProject) return null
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

const listedOf = (data?: Project) =>
  data
    ? {
        roots: projectRoots(data.services, data.owners ?? []),
        services: withoutOwnedJobs(data).services,
      }
    : { roots: [], services: [] }

// The databases are read on their own: a person may list them when the project document is
// refused.
function Services({ project, data }: { project: string; data?: Project }) {
  const t = useT()
  const databases = reading(useQuery(databasesQuery(project)))
  const { roots, services } = listedOf(data)
  const groups = groupListed(roots, databases.state === "known" ? databases.data.items : [])
  if (groups.length > 0)
    return (
      <ServiceMenus key={project} project={project} services={services}>
        <ServiceGroups project={project} groups={groups} />
      </ServiceMenus>
    )
  if (!data || databases.state === "loading") return null
  return (
    <p className="px-2 py-1 text-xs text-tertiary">
      {t(
        databases.state === "failed" || databases.data.errors.length
          ? "clusterUsage.servicesUnreadable"
          : "project.noServices",
      )}
    </p>
  )
}

function ServiceGroups({ project, groups }: { project: string; groups: ListedGroup[] }) {
  const t = useT()
  const place = usePlace()
  const [chosen, setChosen] = useState<Record<string, boolean>>({})
  const isRoot = (ref: Ref) => place.root !== undefined && sameRef(place.root, ref)
  const isCurrent = (service: Service) =>
    (!place.entry && place.service === serviceId(service)) || isRoot(workloadRef(service))
  const isDatabase = (database: Database) =>
    place.database === `${databaseKind(database)}/${database.name}` || isRoot(databaseRef(database))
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
          <GroupMenu key={group.key} group={group}>
            <SidebarMenu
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
              // Held open by the page shown, a click is not a choice to remember.
              open={active || (chosen[group.key] ?? group.items.length <= OPEN_GROUP)}
              onOpenChange={(open) => {
                if (!active) setChosen((previous) => ({ ...previous, [group.key]: open }))
              }}
            >
              {group.items.map((item) => node(item, true))}
            </SidebarMenu>
          </GroupMenu>
        )
      })}
    </>
  )
}

function GroupMenu({ group, children }: { group: ListedGroup; children: React.ReactNode }) {
  const t = useT()
  const services = group.items.flatMap(({ root }) =>
    !root ? [] : root.owner ? root.entries.map((e) => e.service) : [root.lead],
  )
  const target = { services, group: group.key }
  const menu = useServiceMenu(target)
  const { items } = useServiceMenus()
  if (!services.length || !items(target).length) return <>{children}</>
  const { onPointerDown, onKeyDown, onContextMenu, onClickCapture, ...rest } = menu.handlers
  const header = (event: React.SyntheticEvent) =>
    event.target instanceof Element &&
    event.target.closest("button") ===
      event.currentTarget.querySelector(":scope > div > [data-slot=sidebar-menu] > button")
  return (
    <div
      className="relative"
      {...rest}
      onClickCapture={(event) => {
        if (header(event)) onClickCapture(event)
      }}
      onPointerDown={(event) => {
        if (header(event)) onPointerDown(event)
      }}
      onKeyDown={(event) => {
        if (header(event)) onKeyDown(event)
      }}
      onContextMenu={(event) => {
        if (header(event)) onContextMenu(event)
      }}
    >
      <div className="[&>div>button]:pr-9">{children}</div>
      <Button
        className="absolute top-1 right-1"
        variant="ghost"
        size="icon-xs"
        aria-haspopup="menu"
        aria-label={t("notify.more", group.name ?? t("project.ungrouped"))}
        onClick={menu.button}
      >
        <DotsIcon aria-hidden="true" />
      </Button>
    </div>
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
  const serviceMenu = useServiceMenu({ services: only ? [only.service] : [] })
  if (only)
    return (
      <SidebarItem
        tone={child ? "child" : "default"}
        render={
          <Link
            {...serviceMenu.handlers}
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
  const menu = useServiceMenu({ services: [entry.service] })
  const created = ownerCreatedAt(run)
  return (
    <SidebarItem
      tone="child"
      render={
        <Link
          {...menu.handlers}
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
  const menu = useServiceMenu({ services: [service] })
  const status = statusOf(service)
  return (
    <SidebarItem
      tone={child ? "child" : "default"}
      render={
        <Link
          {...menu.handlers}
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
      current={
        place.objectStorage === store.name ||
        (place.root !== undefined && sameRef(place.root, storeRef(store)))
      }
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

function ProjectName({
  project,
  summary,
  missing,
}: {
  project: string
  summary: ReturnType<typeof useProjectSummary>
  missing: boolean
}) {
  return (
    <>
      {summary?.icon ? <ProjectGlyph icon={summary.icon} className="size-5" /> : null}
      {missing ? (
        <span className="min-w-0 flex-1 truncate type-name" translate="no">
          {project}
        </span>
      ) : (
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
      )}
    </>
  )
}
