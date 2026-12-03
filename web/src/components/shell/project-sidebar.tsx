import { useQuery } from "@tanstack/react-query"
import { Link, useRouterState, type LinkProps } from "@tanstack/react-router"
import { Fragment, useMemo } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import CubeIcon from "~icons/ph/cube"
import DatabaseIcon from "~icons/ph/database"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GearSixIcon from "~icons/ph/gear-six"
import HardDrivesIcon from "~icons/ph/hard-drives"
import InfoIcon from "~icons/ph/info"
import SquaresFourIcon from "~icons/ph/squares-four"
import StackIcon from "~icons/ph/stack"

import {
  backupsQuery,
  databasesQuery,
  objectStorageQuery,
  projectQuery,
  withoutOwnedJobs,
} from "@/api/queries"
import { AddMenu } from "@/components/add/menu"
import { RoleIcon, ServiceIcon } from "@/components/service-icon"
import { DockToggle } from "@/components/shell/dock-slot"
import { GroupButton } from "@/components/shell/service-groups"
import { ContextMenu } from "@/components/shell/user-menu"
import { ProjectGlyph } from "@/components/shell/project-glyph"
import { SearchRow } from "@/components/shell/search-row"
import { ProjectSwitcher } from "@/components/shell/switchers"
import { StatusDot, StatusPill, useStatusWord } from "@/components/status"
import { useSidebarObjects } from "@/routes/project/objects.prototype"
import { CapabilitySidebar } from "@/routes/project/capabilities.prototype"
import { FixtureSidebar, fixtureAttention } from "@/routes/project/concepts.prototype"
import { LAX } from "@/routes/project/lax.prototype"
import { PlacementSidebar } from "@/routes/project/placement.prototype"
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
import { remembered } from "@/lib/stores"
import { backupsPrototype, withoutBackups, type VolumeBackup } from "@/model/backup-parts.prototype"
import { backupTargets } from "@/model/backup-targets.prototype"
import { withoutDatabases } from "@/model/database-parts"
import { stateHealth } from "@/model/databases"
import { projectTitle } from "@/model/project"
import {
  apiGroup,
  groupRoots,
  ownerCreatedAt,
  ownerName,
  projectRoots,
  rootHealth,
  type Entry,
  type Owner,
  type Root,
} from "@/model/owners"
import { serviceId, statusOf, type Health, type Project, type Service } from "@/model/service"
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

const roleKube: Record<string, string> = {
  web: "Ingress",
  internal: "Service",
  worker: "Deployment",
  job: "CronJob",
  data: "StatefulSet",
}

type PageEntry = { entry: ProjectEntry; to: string; icon: Icon }

const pages: PageEntry[] = [
  { entry: "overview", to: "/projects/$project", icon: SquaresFourIcon },
  { entry: "settings", to: "/projects/$project/settings", icon: GearSixIcon },
]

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
          <SidebarItem
            render={
              <Link
                to="/projects/$project/settings"
                params={{ project }}
                activeOptions={{ exact: true, includeSearch: false }}
              />
            }
            icon={<InfoIcon aria-hidden="true" />}
            current
          >
            {t("projectSettings.general")}
          </SidebarItem>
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
  const backups = useQuery({
    ...backupsQuery(project),
    enabled: backupsPrototype,
  })
  const split = useMemo(
    () =>
      view.data && backupsPrototype
        ? withoutBackups(withoutDatabases(view.data), backups.data)
        : undefined,
    [view.data, backups.data],
  )
  const data = useMemo(
    () => split?.project ?? (view.data && withoutDatabases(view.data)),
    [split, view.data],
  )
  const summary = useProjectSummary(project)
  const advancedOpen = advancedSection.useValue()
  const advancedHolds = place.entry === "objects"
  // PROTOTYPE: under ?variant= the 物件 entry carries the dot for failing unowned objects.
  const variant = useRouterState({
    select: (s) => (s.location.search as Record<string, unknown>).variant as string | undefined,
  })
  const prototype = variant !== undefined
  // PROTOTYPE G2-lax: the whole sidebar shows the simulated lax project, not this one.
  const lax = variant === "G2-lax"
  const replaced = variant === "I" || variant === "J" || lax
  const selected = useRouterState({
    select: (s) => (s.location.search as Record<string, unknown>).object as string | undefined,
  })

  const pageRow = ({ entry, to, icon: EntryIcon }: PageEntry) => (
    <SidebarItem
      key={entry}
      render={
        <Link to={to} params={{ project }} activeOptions={{ exact: true, includeSearch: false }} />
      }
      icon={<EntryIcon aria-hidden="true" />}
      // Under G2-lax a tree row is the current place, not the page.
      current={place.entry === entry && !(lax && entry === "objects")}
      trailing={
        prototype && entry === "objects" && (!lax || fixtureAttention(LAX)) ? (
          <StatusDot health={(lax && fixtureAttention(LAX)) || "fail"} />
        ) : undefined
      }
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
          {summary?.icon && !lax ? <ProjectGlyph icon={summary.icon} className="size-5" /> : null}
          <Link
            to="/projects/$project"
            params={{ project }}
            activeOptions={{ exact: true, includeSearch: false }}
            className="min-w-0 flex-1 truncate type-name outline-none"
            translate="no"
            title={summary?.displayName ? project : undefined}
          >
            {lax ? "kazan-furtimes-legacy" : projectTitle(summary, project)}
          </Link>
          <ProjectSwitcher current={project} />
        </div>
        {lax ? <p className="truncate text-xs text-tertiary">模擬：lax 叢集上的專案</p> : null}
        {summary?.description && !lax ? (
          <p className="truncate text-xs text-tertiary" title={summary.description}>
            {summary.description}
          </p>
        ) : null}
      </div>
      <SearchRow />
      <SidebarContent>
        <SidebarGroup>{pages.map(pageRow)}</SidebarGroup>
        {variant === "I" ? <PlacementSidebar project={project} selected={selected} /> : null}
        {variant === "J" ? <CapabilitySidebar project={project} selected={selected} /> : null}
        {lax ? <FixtureSidebar project={project} objs={LAX} variant={variant} /> : null}
        <SidebarSection
          className={replaced ? "hidden" : undefined}
          title={t("column.label")}
          action={<ServicesActions project={project} data={data} />}
        >
          {data ? (
            <Services project={project} data={data} volumeBackups={split?.volumeBackups} />
          ) : view.isPending ? (
            <div className="flex flex-col gap-1.5">
              {Array.from({ length: 4 }, (_, i) => (
                <Skeleton key={i} className="h-8 w-full" />
              ))}
            </div>
          ) : null}
        </SidebarSection>
        {replaced ? null : <DatabaseSection project={project} />}
        {replaced ? null : <ObjectStorageSection project={project} />}
        {variant === "H" ? <PrototypeObjects project={project} /> : null}
        <SidebarSection
          className={variant === "H" || variant === "I" || variant === "J" ? "hidden" : undefined}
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
          {!prototype && data && data.resources.length > 0 ? (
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

function ServicesActions({ project, data }: { project: string; data?: Project }) {
  return (
    <>
      {data && data.services.length > 0 ? (
        <GroupButton project={project} services={withoutOwnedJobs(data).services} />
      ) : null}
      <AddMenu project={project} compact />
    </>
  )
}

const attention = (health: Health) => health === "fail" || health === "warn"

function Services({
  project,
  data,
  volumeBackups,
}: {
  project: string
  data: Project
  volumeBackups?: Map<string, VolumeBackup[]>
}) {
  const t = useT()
  const place = usePlace()
  const roots = projectRoots(data.services, data.owners ?? [])
  const groups = groupRoots(roots)
  if (groups.length === 0)
    return <p className="px-2 py-1 text-xs text-tertiary">{t("project.noServices")}</p>
  const isCurrent = (service: Service) => !place.entry && place.service === serviceId(service)
  const holds = (root: Root) =>
    root.owner ? root.entries.some((e) => isCurrent(e.service)) : isCurrent(root.lead)
  const node = (root: Root, child: boolean) =>
    root.owner ? (
      <OwnerRoot
        key={root.owner.id}
        project={project}
        owner={root.owner}
        entries={root.entries}
        child={child}
        isCurrent={isCurrent}
      />
    ) : (
      <Fragment key={serviceId(root.lead)}>
        <ServiceRow
          project={project}
          service={root.lead}
          child={child}
          current={isCurrent(root.lead)}
        />
        {volumeBackups?.get(serviceId(root.lead))?.map((b) => (
          <SidebarItem
            key={b.claim}
            tone="child"
            className="pl-6"
            render={<Link {...serviceLink(project, root.lead, { tab: "storage" })} />}
            icon={<ArchiveIcon aria-hidden="true" />}
            trailing={<HealthDot health={b.failed.length > 0 ? "fail" : b.schedule.rollup} />}
          >
            備份{" "}
            <span translate="no" className="text-tertiary">
              {b.claim}
            </span>
          </SidebarItem>
        ))}
      </Fragment>
    )
  if (groups.length === 1 && groups[0]?.role)
    return <>{groups[0].roots.map((root) => node(root, false))}</>
  const many = roots.length > OPEN_ALL
  return (
    <>
      {groups.map((group) => {
        const trouble = group.roots.filter((root) => attention(rootHealth(root)))
        const failing = trouble.filter((root) => rootHealth(root) === "fail").length
        const active = group.roots.some(holds)
        const label = group.role ? (
          <Tooltip content={roleKube[group.role]}>
            <span>{t(`role.${group.role}`)}</span>
          </Tooltip>
        ) : group.name ? (
          <span translate="no">{group.name}</span>
        ) : (
          <span>{t("project.ungrouped")}</span>
        )
        return (
          <SidebarMenu
            key={group.key}
            icon={
              group.role ? <RoleIcon role={group.role} /> : <FolderSimpleIcon aria-hidden="true" />
            }
            label={label}
            badge={
              <span className="flex shrink-0 items-center gap-1.5 type-nano text-tertiary">
                {group.roots.length}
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
            {group.roots.map((root) => node(root, true))}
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
      <span translate="no">{service.name}</span>
    </SidebarItem>
  )
}

function DatabaseSection({ project }: { project: string }) {
  const t = useT()
  const place = usePlace()
  const items = useQuery(databasesQuery(project)).data?.items ?? []
  if (items.length === 0) return null
  return (
    <SidebarSection title={t("db.title")}>
      {items.map((database) => {
        const backup = backupsPrototype
          ? backupTargets(undefined, [database]).find((b) => b.kind === "database")
          : undefined
        return (
          <Fragment key={`${database.engine}/${database.name}`}>
            <StoreItem
              link={databaseLink(project, database)}
              icon={DatabaseIcon}
              current={place.database === `${databaseKind(database)}/${database.name}`}
              state={database.state}
              name={database.name}
            />
            {backup ? (
              <SidebarItem
                tone="child"
                className="pl-6"
                render={<Link {...databaseLink(project, database, "backups")} />}
                icon={<ArchiveIcon aria-hidden="true" />}
                trailing={
                  <HealthDot
                    health={
                      backup.state === "failing"
                        ? "fail"
                        : backup.state === "running"
                          ? "progress"
                          : "ok"
                    }
                  />
                }
              >
                備份
              </SidebarItem>
            ) : null}
          </Fragment>
        )
      })}
    </SidebarSection>
  )
}

function ObjectStorageSection({ project }: { project: string }) {
  const t = useT()
  const place = usePlace()
  const items = useQuery(objectStorageQuery(project)).data?.items ?? []
  if (items.length === 0) return null
  return (
    <SidebarSection title={t("s3.title")}>
      {items.map((store) => (
        <StoreItem
          key={store.name}
          link={objectStorageLink(project, store)}
          icon={HardDrivesIcon}
          current={place.objectStorage === store.name}
          state={store.state}
          name={store.name}
        />
      ))}
    </SidebarSection>
  )
}

function StoreItem({
  link,
  icon: ItemIcon,
  current,
  state,
  name,
}: {
  link: LinkProps
  icon: Icon
  current: boolean
  state: keyof typeof stateHealth
  name: string
}) {
  const t = useT()
  const word = t(`db.state.${state}`)
  return (
    <SidebarItem
      render={<Link {...link} activeOptions={{ exact: true, includeSearch: false }} />}
      icon={<ItemIcon aria-hidden="true" />}
      current={current}
      trailing={
        <Tooltip content={word}>
          <span className="relative flex size-4 items-center justify-center">
            <StatusDot health={stateHealth[state]} />
            <span className="sr-only">{word}</span>
          </span>
        </Tooltip>
      }
    >
      <span translate="no">{name}</span>
    </SidebarItem>
  )
}

// PROTOTYPE H: the objects no service or database owns, straight in the sidebar.
function PrototypeObjects({ project }: { project: string }) {
  const t = useT()
  const roles = useSidebarObjects(project)
  const selected = useRouterState({
    select: (s) => (s.location.search as Record<string, unknown>).object as string | undefined,
  })
  return (
    <SidebarSection title="物件">
      {roles.length === 0 ? (
        <p className="px-2 py-1 text-xs text-tertiary">沒有服務以外的物件</p>
      ) : null}
      {roles.map(({ role, items, failing }) => (
        <SidebarMenu
          key={role}
          icon={<StackIcon aria-hidden="true" />}
          label={role}
          defaultOpen={failing || items.some((i) => i.key === selected)}
          badge={
            <span className="flex shrink-0 items-center gap-1.5 type-nano text-tertiary">
              {items.length}
              {failing ? <StatusDot health="fail" /> : null}
            </span>
          }
        >
          {items.map((i) => (
            <SidebarItem
              key={i.key}
              current={i.key === selected}
              render={
                <Link
                  to="/projects/$project/objects"
                  params={{ project }}
                  search={{ variant: "H", object: i.key }}
                />
              }
              trailing={
                <span className="flex items-center gap-1.5 type-nano text-tertiary" translate="no">
                  {kindName(t, i.kind)}
                  {i.health === "ok" ? null : <StatusDot health={i.health} />}
                </span>
              }
            >
              <span className="truncate" translate="no">
                {i.name}
              </span>
            </SidebarItem>
          ))}
        </SidebarMenu>
      ))}
    </SidebarSection>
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
