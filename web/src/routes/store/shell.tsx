// The page of something an operator runs, a database or object storage, with a service's tabs.
import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import type { ReactNode } from "react"
import { toast } from "sonner"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"
import TrashIcon from "~icons/ph/trash"

import { useLogsReadable } from "@/api/logs-access"
import { projectQuery } from "@/api/queries"
import { GatedMenuItem, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { PageName, type Renaming } from "@/components/rename"

import { Freshness, RefreshItem } from "@/components/freshness"
import { useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { copyText } from "@/lib/copy"
import { cn } from "@/lib/utils"
import type { Gate } from "@/components/gate"
import {
  modeSearch,
  podSearch,
  previousSearch,
  tabSearch,
  type DatabaseTab,
  type ObjectStorageTab,
  type ServiceMode,
} from "@/routes/search"
import type { Event } from "@/model/service"
import type { LogSource } from "@/routes/service/log-toolbar"
import { TabRow } from "@/routes/service/tab-row"
import { Events, MemberLogs, ModeSwitch } from "@/routes/service/views"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

/** One tab: its trigger, and what its panel shows while it is the tab shown. */
export type ShellTab<Tab extends string> = {
  id: Tab
  icon: Icon
  label: string
  /** False hides the tab and its panel. */
  when?: boolean
  /** Beside the label, such as a mark for an edit that waits in this tab. */
  mark?: ReactNode
  /** Keeps the panel mounted while another tab is shown. */
  keepMounted?: boolean
  render: () => ReactNode
}

export function StoreShell<Tab extends string>({
  project,
  icon,
  renaming,
  state,
  kind,
  updatedAt,
  failed,
  actions,
  banner,
  tab,
  tabs,
  tabsLabel,
  onTab,
  fill = true,
  children,
}: {
  project: string
  icon: ReactNode
  renaming: Renaming
  /** Its state as a badge. Overview says it on its first card instead. */
  state: ReactNode
  /** The engine and version, or the resource's own name, beside the name. */
  kind?: ReactNode
  updatedAt: number
  /** The last refresh failed, so what the page shows is out of date. */
  failed: boolean
  actions: ReactNode
  /** Between the header and the tabs. */
  banner?: ReactNode
  tab: Tab
  tabs: ShellTab<Tab>[]
  tabsLabel: string
  onTab: (tab: Tab) => void
  /** Whether Logs takes the height of the window; not while it shows events. */
  fill?: boolean
  /** After the panels: what belongs to the page, not to a tab. */
  children?: ReactNode
}) {
  const wide = tab === "logs" && fill
  const shown = tabs.filter(({ when }) => when !== false)
  return (
    <Tabs
      value={tab}
      onValueChange={(value) => onTab(value as Tab)}
      variant="page"
      className={cn("flex flex-1 flex-col", wide && "min-h-0")}
    >
      <header className="shrink-0">
        <PageColumn width="content">
          <TitleRow
            project={project}
            icon={icon}
            renaming={renaming}
            kind={kind}
            state={tab === "overview" ? null : state}
            updatedAt={updatedAt}
            failed={failed}
            actions={actions}
          />
          {banner}
          <ShellTabList tabs={shown} label={tabsLabel} />
        </PageColumn>
      </header>
      <PageColumn
        width="content"
        className={cn("mt-3 md:mt-5", wide ? "mb-4 min-h-0 flex-1" : "mb-16")}
      >
        <ShellPanels tab={tab} tabs={shown} fill={wide} />
        {children}
      </PageColumn>
    </Tabs>
  )
}

function TitleRow({
  project,
  icon,
  renaming,
  kind,
  state,
  updatedAt,
  failed,
  actions,
}: {
  project: string
  icon: ReactNode
  renaming: Renaming
  kind?: ReactNode
  state: ReactNode
  updatedAt: number
  failed: boolean
  actions: ReactNode
}) {
  return (
    <div className="flex items-center gap-3 py-4 md:py-6">
      <span className="flex size-10 shrink-0 items-center justify-center rounded-xl border border-main bg-card">
        {icon}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1">
          <PageName project={project} renaming={renaming} />
          {kind ? <span className="min-w-0 truncate text-sm text-secondary">{kind}</span> : null}
          {state}
        </div>
        {failed ? <Freshness project={project} updatedAt={updatedAt} failed /> : null}
      </div>
      <div className="flex shrink-0 items-center gap-1.5">{actions}</div>
    </div>
  )
}

/** What is beside a store's title: its engine, and its own name when the title is another. */
export function useStoreKind(
  engine: ReactNode,
  store: { name: string; displayName?: string | null },
): ReactNode {
  const t = useT()
  if (!store.displayName) return engine
  return (
    <>
      {engine}
      {t("common.sep")}
      <span translate="no">{store.name}</span>
    </>
  )
}

/** What both store pages read: the tab shown, who may read logs, the person's gates, and a planner
 * that goes back to the project after a delete. */
export function useStorePage<Tab extends DatabaseTab | ObjectStorageTab>(
  project: string,
  asked: Tab | undefined,
  all: readonly Tab[],
) {
  const leave = useNavigate()
  const go = useNavigate()
  return {
    setTab: (next: Tab) => void go({ to: ".", search: tabSearch(next), hash: "" }),
    setPod: (pod?: string) => void go({ to: ".", search: podSearch(pod), replace: true }),
    setPrevious: (previous?: boolean) =>
      void go({ to: ".", search: previousSearch(previous), replace: true }),
    logsOf: (pod: string) => void go({ to: ".", search: { tab: "logs", pod }, hash: "" }),
    setMode: (mode?: ServiceMode) => void go({ to: ".", search: modeSearch(mode), hash: "" }),
    onEvents: () => void go({ to: ".", search: { tab: "logs", mode: "events" }, hash: "" }),
    tab: asked !== undefined && all.includes(asked) ? asked : ("overview" as Tab),
    logs: useLogsReadable(project),
    gates: useGates(project),
    deleter: usePlanner(
      project,
      () =>
        void leave({
          to: "/projects/$project",
          params: { project },
          search: {},
        }),
    ),
  }
}

/** The logs of a store's members and, as their second view, its events, which are all there is for a
 * person who may not read logs. */
export function LogsAndEvents({
  project,
  source,
  events,
  logs,
  search,
  page,
}: {
  project: string
  source: LogSource
  events: Event[]
  logs: boolean
  search: { mode?: ServiceMode; pod?: string; previous?: boolean }
  page: Pick<ReturnType<typeof useStorePage>, "setPod" | "setPrevious" | "setMode">
}) {
  const unreadable = useQuery(projectQuery(project)).data?.errors ?? []
  const views = logs ? <ModeSwitch tab="logs" mode={search.mode} onMode={page.setMode} /> : null
  if (!logs || search.mode === "events")
    return (
      <div className="flex flex-col gap-4">
        {views}
        <Events events={events} pod={search.pod} unreadable={unreadable} onPod={page.setPod} />
      </div>
    )
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4">
      {views}
      <MemberLogs
        project={project}
        source={source}
        pod={search.pod}
        onPodChange={page.setPod}
        previous={search.previous}
        onPreviousChange={page.setPrevious}
      />
    </div>
  )
}

/** The ⋯ menu: refresh, copy the object's name, other items, then delete when `onDelete` is given. */
export function StoreMenu({
  project,
  updatedAt,
  copy,
  deleteGate,
  deleteLabel,
  onDelete,
  children,
}: {
  project: string
  updatedAt: number
  copy: string
  deleteGate?: Gate
  deleteLabel?: string
  onDelete?: () => void
  children?: ReactNode
}) {
  const t = useT()
  const copyName = () => copyText(copy, () => toast.success(t("common.copied")))
  return (
    <Menu>
      <MenuTrigger
        render={<Button variant="outline" size="icon-sm" aria-label={t("service.more")} />}
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end" className="w-72">
        <RefreshItem project={project} updatedAt={updatedAt} />
        <MenuItem onClick={() => void copyName()}>
          <CopyIcon aria-hidden="true" />
          {t("service.copyName")}
        </MenuItem>
        {children}
        {deleteGate && onDelete ? (
          <>
            <MenuSeparator />
            <GatedMenuItem gate={deleteGate} onClick={onDelete}>
              <TrashIcon aria-hidden="true" />
              {deleteLabel}
            </GatedMenuItem>
          </>
        ) : null}
      </MenuContent>
    </Menu>
  )
}

function ShellTabList<Tab extends string>({
  tabs,
  label,
}: {
  tabs: ShellTab<Tab>[]
  label: string
}) {
  return (
    <TabRow>
      <TabsList aria-label={label} className="w-full">
        {tabs.map(({ id, icon: TabIcon, label, mark }) => (
          <TabsTrigger key={id} value={id} className="flex-1">
            <TabIcon aria-hidden="true" className="max-sm:hidden" />
            <span className="relative">
              {label}
              {mark ? (
                <span className="absolute top-1/2 left-full ml-1 -translate-y-1/2">{mark}</span>
              ) : null}
            </span>
          </TabsTrigger>
        ))}
      </TabsList>
    </TabRow>
  )
}

function ShellPanels<Tab extends string>({
  tab,
  tabs,
  fill,
}: {
  tab: Tab
  tabs: ShellTab<Tab>[]
  fill: boolean
}) {
  return tabs.map(({ id, keepMounted, render }) => (
    <TabsContent
      key={id}
      value={id}
      keepMounted={keepMounted}
      className={fill && id === tab ? "flex min-h-0 flex-col" : undefined}
    >
      {tab === id || keepMounted ? render() : null}
    </TabsContent>
  ))
}
