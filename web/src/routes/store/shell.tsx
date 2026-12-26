// The page of something an operator runs, a database or object storage, with a service's tabs.
import { useQuery } from "@tanstack/react-query"
import { Link, useNavigate } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import { toast } from "sonner"
import CodeIcon from "~icons/ph/code"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"
import TrashIcon from "~icons/ph/trash"

import { useLogsReadable } from "@/api/logs-access"
import { projectQuery } from "@/api/queries"
import type { Act } from "@/components/act"
import { useGates, type Gate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { RenameItem, type NameEdit } from "@/components/rename"

import { RefreshItem } from "@/components/freshness"
import { useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { copyText } from "@/lib/copy"
import type { Ref } from "@/lib/objects"
import { objectsLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import {
  podSearch,
  previousSearch,
  sourceSearch,
  tabSearch,
  type DatabaseTab,
  type ObjectStorageTab,
} from "@/routes/search"
import { TabRow } from "@/routes/service/tab-row"
import { PageBar, PhoneItems } from "@/routes/store/bar"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { Tabs, TabsList, TabsContent, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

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
  icon,
  edit,
  state,
  since,
  address,
  failing,
  actions,
  banner,
  tab,
  tabs,
  tabsLabel,
  onTab,
  children,
}: {
  icon: ReactNode
  edit: NameEdit
  /** Its state (`BarState`), which no tab says again. */
  state: ReactNode
  since?: ReactNode
  /** Where it is reached: the bar's second line. */
  address: ReactNode
  failing?: boolean
  /** The menu among them, before the button for what comes next. */
  actions: ReactNode
  /** Above every tab's content. */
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
      <header className="shrink-0 border-b border-border bg-card">
        <PageColumn width="content">
          <div>
            <PageBar
              icon={icon}
              edit={edit}
              state={state}
              since={since}
              address={address}
              failing={failing}
            >
              {actions}
            </PageBar>
            <ShellTabList tabs={shown} label={tabsLabel} />
          </div>
        </PageColumn>
      </header>
      <PageColumn width="content" className={cn("mt-4", wide ? "mb-4 min-h-0 flex-1" : "mb-16")}>
        <div className="flex min-h-0 flex-1 flex-col">
          {banner ? <div className="mb-3 flex flex-col gap-2 empty:hidden">{banner}</div> : null}
          <ShellPanels tab={tab} tabs={shown} />
          {children}
        </div>
      </PageColumn>
    </Tabs>
  )
}

/** What a store is: its engine, and its own name when the title is another. */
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
  const tab = asked !== undefined && all.includes(asked) ? asked : ("overview" as Tab)
  const [opened, setOpened] = useState(tab === "settings")
  if (tab === "settings" && !opened) setOpened(true)
  return {
    setTab: (next: Tab) => void go({ to: ".", search: tabSearch(next), hash: "" }),
    setPod: (pod?: string) => void go({ to: ".", search: podSearch(pod), replace: true }),
    setPrevious: (previous?: boolean) =>
      void go({ to: ".", search: previousSearch(previous), replace: true }),
    logsOf: (pod: string) => void go({ to: ".", search: { tab: "logs", pod }, hash: "" }),
    tab,
    /** Settings keeps its edits while another tab is shown. */
    keepMounted: (id: Tab) => id === "settings" && opened,
    /** Without the right to read logs, the Logs tab holds the events alone. */
    logsLabel: logs ? ("tab.logs" as const) : ("tab.events" as const),
    openEvents: () =>
      void go({ to: ".", search: { tab: "logs", source: "events" as const }, hash: "" }),
    setSource: (source?: "events") =>
      void go({ to: ".", search: sourceSearch(source), replace: true }),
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

/** The ⋯ menu: on a phone the bar's buttons, then refresh, rename, copy the object's name, other
 * items, and delete when `onDelete` is given. */
export function StoreMenu({
  project,
  updatedAt,
  edit,
  acts = [],
  copy,
  deleteGate,
  deleteLabel,
  onDelete,
  children,
}: {
  project: string
  updatedAt: number
  edit: NameEdit
  /** The bar's buttons, which a phone has no room for. */
  acts?: (Act | undefined)[]
  copy: string
  deleteGate?: Gate
  deleteLabel?: string
  onDelete?: () => void
  children?: ReactNode
}) {
  const t = useT()
  const deletes = onDelete && deleteGate?.open
  const copyName = () => copyText(copy, () => toast.success(t("common.copied")))
  return (
    <Menu>
      <MenuTrigger render={<Button variant="secondary" icon aria-label={t("service.more")} />}>
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end" className="w-72">
        <PhoneItems acts={acts} />
        <RefreshItem project={project} updatedAt={updatedAt} />
        <RenameItem edit={edit} />
        <MenuItem onClick={() => void copyName()}>
          <CopyIcon aria-hidden="true" />
          {t("service.copyName")}
        </MenuItem>
        {children}
        {deletes ? (
          <>
            <MenuSeparator />
            <MenuItem onClick={onDelete}>
              <TrashIcon aria-hidden="true" />
              {deleteLabel}
            </MenuItem>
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
    <TabRow names={tabs.map((tab) => tab.label).join()}>
      <TabsList aria-label={label}>
        {tabs.map(({ id, icon: TabIcon, label, mark }) => (
          <TabsTrigger key={id} value={id}>
            <TabIcon
              aria-hidden="true"
              className="group-data-compact/tabs-row:hidden max-sm:hidden"
            />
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

/** To the objects that a service, database or object store is made of. */
export const YamlItem = ({ project, root }: { project: string; root: Ref }) => (
  <MenuItem render={<Link {...objectsLink(project, root)} />}>
    <CodeIcon aria-hidden="true" />
    YAML
  </MenuItem>
)
