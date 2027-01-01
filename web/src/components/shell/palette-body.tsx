// https://base-ui.com/react/components/autocomplete#command-palette
// oxlint-disable-next-line no-restricted-imports -- the design system has no inline autocomplete (command list) yet
import { Autocomplete } from "@base-ui/react/autocomplete"
import { useQueries, useQuery } from "@tanstack/react-query"
import { useRouter } from "@tanstack/react-router"
import { useState } from "react"
import ArrowRightIcon from "~icons/ph/arrow-right"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import DatabaseIcon from "~icons/ph/database"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GitBranchIcon from "~icons/ph/git-branch"
import HardDrivesIcon from "~icons/ph/hard-drives"
import UploadSimpleIcon from "~icons/ph/upload-simple"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"
import MoonIcon from "~icons/ph/moon"
import PackageIcon from "~icons/ph/package"
import PlusIcon from "~icons/ph/plus"
import SlidersHorizontalIcon from "~icons/ph/sliders-horizontal"
import TerminalWindowIcon from "~icons/ph/terminal-window"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import TranslateIcon from "~icons/ph/translate"

import type { Schemas } from "@/api/client"
import { logsReadable } from "@/api/logs-access"
import { databasesQuery, objectStorageQuery } from "@/api/queries/databases"
import { namespaceQuery, projectQuery, projectsQuery } from "@/api/queries/projects"
import { toolsQuery } from "@/api/queries/pods"
import { useAddChoices, type AddChoices } from "@/components/add/menu"
import { usePages } from "@/components/gate"
import {
  entryItems,
  groupItems,
  pageActions,
  shownItems,
  storeItems,
  type Group,
  type GroupNames,
  type Item,
} from "@/components/shell/palette-items"
import { useOpenTerminal, useOwnTerminal } from "@/components/open-terminal"
import { localeName, locales, useI18n, useT, type Locale, type Translate } from "@/i18n"
import { dock, openKubectl, toggleDock } from "@/lib/dock"
import { databaseLink, objectStorageLink, serviceLink, usePlace } from "@/lib/place"
import { useOutside } from "@/lib/project-name"
import { palette, recent, remember } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { engineName } from "@/model/databases"
import { readable } from "@/model/project"
import { serviceTitle, isTask, serviceId, type Service } from "@/model/service"
import { toolsLauncher } from "@/model/terminal"
import { cycleTheme } from "@/theme"

const projectHint = (project: Schemas.ProjectSummary) => {
  if (project.adopted) return "projects.adopted"
  return project.system ? "outside.system" : "projects.notAdded"
}

const projectItems = (
  t: Translate,
  group: string,
  projects: readonly Schemas.ProjectSummary[],
  href: (project: string) => string,
): Item[] =>
  projects.map((p) => ({
    id: `project:${p.name}`,
    group,
    label: p.name,
    hint: t(projectHint(p)),
    icon: FolderSimpleIcon,
    href: href(p.name),
  }))

export function PaletteBody() {
  const t = useT()
  const router = useRouter()
  const place = usePlace()
  const mayComponents = usePages(["components"]).open
  const href = (...link: Parameters<typeof serviceLink>) =>
    router.buildLocation(serviceLink(...link)).href
  const { locale, setLocale } = useI18n()
  const [query, setQuery] = useState("")
  const projects = useQuery(projectsQuery)
  const listed = readable(projects.data?.items ?? [])
  const adopted = listed.filter((p) => p.adopted)
  // Services come from the list. A project's pods, domains and objects need its document: the
  // one on screen always, the others once a query of two letters or more could name them. Not
  // polled: polling every project would multiply the cluster reads.
  const deep = query.trim().length >= 2
  const views = useQueries({
    queries: adopted.map((p) => ({
      ...projectQuery(p.name),
      enabled: deep || p.name === place.project,
    })),
  })
  const namespaces = useQueries({
    queries: adopted.map((p) => ({
      ...namespaceQuery(p.name),
      enabled: deep || p.name === place.project,
    })),
  })
  const logs = (project: string) =>
    logsReadable(namespaces.find((n) => n.data?.name === project)?.data)
  const tools = useQuery({ ...toolsQuery(place.project ?? ""), enabled: !!place.project })
  // Nothing is created in a namespace that is not a project.
  const outside = useOutside(place.project)
  const added = outside ? undefined : place.project
  const adds = useAddChoices(added)
  const own = useOwnTerminal()
  const open = useOpenTerminal()

  const items: Item[] = []
  const g = {
    recent: t("palette.recent"),
    projects: t("shell.projects"),
    services: t("project.services"),
    pods: t("pod.pods"),
    domains: t("common.domains"),
    objects: t("project.entry.objects"),
    actions: t("palette.actions"),
  }
  const recents = useRecentItems(g)
  const stores = useStoreItems(g, place.project)
  if (!query) items.push(...recents)

  const currentKey = place.service
  const currentProject = views.find((v) => v.data?.namespace === place.project)?.data
  const current = currentProject?.services.find((s) => serviceId(s) === currentKey)
  // Verbs for the service on screen; for the others, they show once the query names them.
  const verbs = (project: string, s: Service, prefix: string) =>
    serviceVerbs(t, g.actions, prefix, s, {
      href: (tab) => href(project, s, { tab }),
      logs: logs(project),
      openTerminal: () => open.service(project, s),
    })
  if (current && place.project) items.push(...verbs(place.project, current, "action"))
  const project = place.project
  if (project && toolsLauncher(tools.data, tools.error).ready)
    items.push(toolsItem(t, g.actions, project))
  if (added && adds)
    items.push(
      ...addItems(
        t,
        g.actions,
        added,
        adds,
        router.buildLocation({ to: "/projects/$project/create", params: { project: added } }).href,
      ),
    )
  if (added)
    items.push({
      id: "action:create",
      keywords: "yaml new object manifest",
      group: g.actions,
      label: t("create.palette", added),
      icon: PlusIcon,
      href: router.buildLocation({
        to: "/projects/$project/create/yaml",
        params: { project: added },
      }).href,
    })

  items.push(
    ...projectItems(
      t,
      g.projects,
      listed,
      (name) => router.buildLocation({ to: "/projects/$project", params: { project: name } }).href,
    ),
    ...entryItems({
      t,
      href,
      adopted,
      views: views.map((v) => v.data),
      current,
      query,
      logs,
      verbs,
      groups: g,
      objectHref: (namespace, object) =>
        router.buildLocation({
          to: "/projects/$project/objects",
          params: { project: namespace },
          search: { object },
        }).href,
    }),
  )

  items.push(...stores)

  items.push(...dockItems(t, g.actions, own))
  items.push({
    id: "action:theme",
    group: g.actions,
    label: t("palette.toggleTheme"),
    icon: MoonIcon,
    run: cycleTheme,
  })
  items.push(...pageActions(t, g, { components: mayComponents }))
  items.push(...localeItems(t, g.actions, locale, setLocale))

  const shown = shownItems(items, query, g)

  const choose = (item: Item | undefined) => {
    if (!item) return
    palette.set(false)
    if (item.href) {
      if (!item.id.startsWith("action:"))
        remember({
          id: item.id.replace(/^recent:/, ""),
          label: item.label,
          hint: item.hint ?? "",
          href: item.href,
        })
      router.history.push(item.href)
    }
    item.run?.()
  }

  const groups = groupItems(shown)

  return (
    <Autocomplete.Root
      open
      inline
      items={groups}
      filter={null}
      value={query}
      onValueChange={setQuery}
      itemToStringValue={(item: Item) => item.label}
      autoHighlight="always"
      keepHighlight
    >
      <div className="flex items-center gap-2.5 border-b px-4">
        <MagnifyingGlassIcon className="size-4.5 text-muted-foreground" aria-hidden="true" />
        <Autocomplete.Input
          // oxlint-disable-next-line jsx-a11y/no-autofocus -- the palette exists to be typed into
          autoFocus
          aria-label={t("palette.search")}
          className="h-13 w-full bg-transparent type-heading font-normal outline-none placeholder:text-muted-foreground"
        />
        <kbd className="rounded border bg-muted px-1.5 type-nano leading-normal text-muted-foreground">
          esc
        </kbd>
      </div>
      <Autocomplete.Empty className="px-3 py-6 text-center text-sm text-muted-foreground empty:hidden">
        {t("palette.empty")}
      </Autocomplete.Empty>
      <Autocomplete.List className="flex max-h-palette flex-col overflow-y-auto p-1.5 empty:hidden">
        {(group: Group) => (
          <Autocomplete.Group key={group.label} items={group.items}>
            <Autocomplete.GroupLabel className="px-2.5 pt-2.5 pb-1 type-meta font-medium text-muted-foreground">
              {group.label}
            </Autocomplete.GroupLabel>
            <Autocomplete.Collection>
              {(item: Item) => {
                const ItemIcon = item.icon
                return (
                  <Autocomplete.Item
                    key={item.id}
                    value={item}
                    onClick={() => choose(item)}
                    className="group flex h-9 cursor-default items-center gap-2.5 rounded-lg px-2.5 text-sm outline-none data-highlighted:bg-selected"
                  >
                    {item.node ?? (
                      <>
                        {ItemIcon ? (
                          <ItemIcon className="size-4 text-muted-foreground" aria-hidden="true" />
                        ) : null}
                        <span className="truncate" translate="no">
                          {item.label}
                        </span>
                      </>
                    )}
                    {item.hint ? (
                      <span className="ml-auto truncate pl-3 type-micro leading-4 text-muted-foreground">
                        {item.hint}
                      </span>
                    ) : null}
                    <ArrowRightIcon
                      className={cn(
                        "hidden size-3.5 text-muted-foreground group-data-highlighted:block",
                        !item.hint && "ml-auto",
                      )}
                      aria-hidden="true"
                    />
                  </Autocomplete.Item>
                )
              }}
            </Autocomplete.Collection>
          </Autocomplete.Group>
        )}
      </Autocomplete.List>
      <div className="flex items-center gap-3 border-t bg-muted/40 px-4 py-2 type-micro leading-normal text-muted-foreground">
        <span>↑↓ {t("palette.move")}</span>
        <span>↵ {t("palette.open")}</span>
      </div>
    </Autocomplete.Root>
  )
}

const useRecentItems = (groups: GroupNames): Item[] =>
  recent.useValue().map((r) => ({
    id: `recent:${r.id}`,
    group: groups.recent,
    label: r.label,
    hint: r.hint,
    icon: ClockCounterClockwiseIcon,
    href: r.href,
  }))

/** The databases and object stores the sidebar lists. */
function useStoreItems(groups: GroupNames, project: string | undefined): Item[] {
  const router = useRouter()
  const enabled = !!project
  const databases = useQuery({ ...databasesQuery(project ?? ""), enabled }).data?.items ?? []
  const stores = useQuery({ ...objectStorageQuery(project ?? ""), enabled }).data?.items ?? []
  if (!project) return []
  return storeItems(groups, project, [
    ...databases.map((database) => ({
      ...database,
      icon: DatabaseIcon,
      href: router.buildLocation(databaseLink(project, database)).href,
    })),
    ...stores.map((store) => ({
      ...store,
      icon: HardDrivesIcon,
      href: router.buildLocation(objectStorageLink(project, store)).href,
    })),
  ])
}

/** The ways to deploy in the project on screen. */
function addItems(
  t: Translate,
  group: string,
  project: string,
  adds: AddChoices,
  pageHref: string,
): Item[] {
  const items: Item[] = []
  if (!adds.none)
    items.push({
      id: "action:create-service",
      keywords: "new add deploy app template database service",
      group,
      label: t("project.entry.create"),
      hint: project,
      icon: PlusIcon,
      href: pageHref,
    })
  if (adds.image)
    items.push({
      id: "action:add-image",
      keywords: "docker container deploy service new",
      group,
      label: t("add.palette.image", project),
      icon: PackageIcon,
      run: () => adds.open(project, "image"),
    })
  if (adds.git.open)
    items.push(
      {
        id: "action:add-git",
        keywords: "git github gitlab repository build deploy service new",
        group,
        label: t("add.palette.git", project),
        icon: GitBranchIcon,
        run: () => adds.open(project, "git"),
      },
      {
        id: "action:add-upload",
        keywords: "upload folder zip build deploy service new",
        group,
        label: t("add.palette.upload", project),
        icon: UploadSimpleIcon,
        run: () => adds.open(project, "upload"),
      },
    )
  for (const { engine } of adds.databases.filter((d) => d.installed))
    items.push({
      id: `action:add-${engine}`,
      keywords: "database new",
      group,
      label: t("add.palette.database", engineName(engine), project),
      icon: DatabaseIcon,
      run: () => adds.open(project, engine),
    })
  return items
}

/** Zeabur Desktop has no dock to show. */
function dockItems(t: Translate, group: string, own: ReturnType<typeof useOwnTerminal>): Item[] {
  if (own === "app") return []
  return [
    {
      id: "action:dock",
      keywords: "terminal shell dock console",
      group,
      label: dock.get().open ? t("dock.hide") : t("dock.show"),
      icon: TerminalWindowIcon,
      run: toggleDock,
    },
  ]
}

const toolsItem = (t: Translate, group: string, project: string): Item => ({
  id: "action:tools",
  keywords: "kubectl helm terminal shell",
  group,
  label: t("action.openToolsTerminal"),
  icon: TerminalWindowIcon,
  run: () => openKubectl(project),
})

function serviceVerbs(
  t: Translate,
  group: string,
  prefix: string,
  s: Service,
  to: {
    href: (tab: "logs" | "variables" | "deployments") => string
    logs: boolean
    openTerminal: () => void
  },
): Item[] {
  const title = serviceTitle(s)
  return [
    ...(to.logs
      ? [
          {
            id: `${prefix}:logs`,
            keywords: `logs log ${s.name}`,
            group,
            label: t("palette.openLogs", title),
            icon: TextAlignLeftIcon,
            href: to.href("logs"),
          },
        ]
      : []),
    ...(isTask(s.kind)
      ? []
      : [
          {
            id: `${prefix}:terminal`,
            keywords: `terminal shell exec ${s.name}`,
            group,
            label: t("palette.openTerminal", title),
            icon: TerminalWindowIcon,
            run: to.openTerminal,
          },
        ]),
    {
      id: `${prefix}:variables`,
      keywords: `variables env ${s.name}`,
      group,
      label: t("palette.openVariables", title),
      icon: SlidersHorizontalIcon,
      href: to.href("variables"),
    },
    {
      id: `${prefix}:changes`,
      keywords: `deployments changes releases history rollback ${s.name}`,
      group,
      label: t("palette.openChanges", title),
      icon: ClockCounterClockwiseIcon,
      href: to.href("deployments"),
    },
  ]
}

const localeItems = (
  t: Translate,
  group: string,
  current: Locale,
  choose: (value: Locale) => void,
): Item[] =>
  locales
    .filter((value) => value !== current)
    .map((value) => ({
      id: `action:locale:${value}`,
      group,
      label: `${t("settings.language")}${t("common.colon")}${localeName(value)}`,
      icon: TranslateIcon,
      run: () => choose(value),
    }))
