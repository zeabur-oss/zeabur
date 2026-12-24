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

import { Freshness } from "@/components/freshness"
import { useI18n, useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { formatDate } from "@/lib/format"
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
import { TabRow } from "@/routes/service/tab-row"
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
  created,
  updatedAt,
  failed,
  actions,
  banner,
  tab,
  tabs,
  tabsLabel,
  onTab,
  children,
}: {
  project: string
  icon: ReactNode
  renaming: Renaming
  state: ReactNode
  /** The engine and version, under the name. */
  kind?: string
  created?: string | null
  updatedAt: number
  failed: boolean
  actions: ReactNode
  /** Between the header and the tabs. */
  banner?: ReactNode
  tab: Tab
  tabs: ShellTab<Tab>[]
  tabsLabel: string
  onTab: (tab: Tab) => void
  /** After the panels: what belongs to the page, not to a tab. */
  children?: ReactNode
}) {
  const wide = tab === "logs"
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
          <div className="flex flex-wrap items-start gap-x-3 gap-y-3 py-4 md:py-6">
            <span className="flex size-10 shrink-0 items-center justify-center rounded-xl border border-main bg-card">
              {icon}
            </span>
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <div className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1">
                <PageName project={project} renaming={renaming} />
                {state}
              </div>
              <ShellMeta
                project={project}
                kind={kind}
                created={created}
                updatedAt={updatedAt}
                failed={failed}
              />
            </div>
            <div className="flex shrink-0 items-center gap-1.5 max-sm:w-full max-sm:pl-13">
              {actions}
            </div>
          </div>
          {banner}
          <ShellTabList tabs={shown} label={tabsLabel} />
        </PageColumn>
      </header>
      <PageColumn width="content" className={cn("mt-4", wide ? "mb-4 min-h-0 flex-1" : "mb-16")}>
        <ShellPanels tab={tab} tabs={shown} />
        {children}
      </PageColumn>
    </Tabs>
  )
}

/** What is under a store's title: its engine, and its own name when the title is another. */
export function useStoreKind(engine: string, store: { name: string; displayName?: string | null }) {
  const t = useT()
  return store.displayName ? `${engine}${t("common.sep")}${store.name}` : engine
}

/** What both store pages read: the tab shown, who may read logs, the person's gates, unreadable
 * kinds, and a planner that goes back to the project after a delete. */
export function useStorePage<Tab extends DatabaseTab | ObjectStorageTab>(
  project: string,
  asked: Tab | undefined,
  all: readonly Tab[],
) {
  const leave = useNavigate()
  const go = useNavigate()
  const logs = useLogsReadable(project)
  const shown = all.filter((value) => value !== "logs" || logs)
  return {
    setTab: (next: Tab) => void go({ to: ".", search: tabSearch(next), hash: "" }),
    setPod: (pod?: string) => void go({ to: ".", search: podSearch(pod), replace: true }),
    setPrevious: (previous?: boolean) =>
      void go({ to: ".", search: previousSearch(previous), replace: true }),
    logsOf: (pod: string) => void go({ to: ".", search: { tab: "logs", pod }, hash: "" }),
    setMode: (mode?: ServiceMode) => void go({ to: ".", search: modeSearch(mode), hash: "" }),
    tab: asked !== undefined && shown.includes(asked) ? asked : ("overview" as Tab),
    shown,
    gates: useGates(project),
    unreadable: useQuery(projectQuery(project)).data?.errors ?? [],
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

/** The ⋯ menu: copy the object's name, other items, then delete when `onDelete` is given. */
export function StoreMenu({
  copy,
  deleteGate,
  deleteLabel,
  onDelete,
  children,
}: {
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

function ShellPanels<Tab extends string>({ tab, tabs }: { tab: Tab; tabs: ShellTab<Tab>[] }) {
  return tabs.map(({ id, keepMounted, render }) => (
    <TabsContent
      key={id}
      value={id}
      keepMounted={keepMounted}
      className={tab === "logs" && id === "logs" ? "flex min-h-0 flex-col" : undefined}
    >
      {tab === id || keepMounted ? render() : null}
    </TabsContent>
  ))
}

function ShellMeta({
  project,
  kind,
  created,
  updatedAt,
  failed,
}: {
  project: string
  kind?: string
  created?: string | null
  updatedAt: number
  failed: boolean
}) {
  const t = useT()
  const { locale } = useI18n()
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-secondary">
      {kind ? <span className="whitespace-nowrap">{kind}</span> : null}
      {created ? (
        <span className="whitespace-nowrap">
          {t("service.created", formatDate(created, locale))}
        </span>
      ) : null}
      <Freshness project={project} updatedAt={updatedAt} failed={failed} />
    </div>
  )
}
