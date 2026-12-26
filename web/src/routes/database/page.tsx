// One database an operator runs, with a service's tabs: how it is and how to reach it, its
// members' logs and events, its backups, and its settings with the operator's object as YAML.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import type { ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import DatabaseIcon from "~icons/ph/database"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import GearSixIcon from "~icons/ph/gear-six"
import InfoIcon from "~icons/ph/info"
import FolderIcon from "~icons/ph/folder"
import PlugsConnectedIcon from "~icons/ph/plugs-connected"
import TerminalWindowIcon from "~icons/ph/terminal-window"
import TextAlignLeftIcon from "~icons/ph/text-align-left"

import { isUnread, type Schemas } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import { DatabaseState, EngineVersion } from "@/components/databases"
import { GatedMenuItem, GateTip, useGate } from "@/components/gate"
import { useOpenTerminal } from "@/components/open-terminal"
import { usePlanner } from "@/components/plan/planner"
import { Column, MissingIn } from "@/components/page"
import { Problem } from "@/components/problem"
import { refusedAmong, UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import {
  backsUp,
  databaseRef,
  deleteDatabase,
  databaseEventObjects,
  exportTool,
  exportUrl,
  restartDatabase,
  type Database,
} from "@/model/databases"
import type { Gate } from "@/components/gate"
import { useEventsAbout } from "@/routes/project/data"
import { DatabaseBackups } from "@/routes/database/backups"
import { DatabaseConnection } from "@/routes/database/connection"
import { DatabaseFiles } from "@/routes/database/files"
import { DatabaseOverview } from "@/routes/database/overview"
import { databaseRenaming, DatabaseSettings } from "@/routes/database/settings"
import { databaseTabs, type DatabaseTab } from "@/routes/search"
import {
  StoreMenu,
  StoreShell,
  useStoreKind,
  useStorePage,
  type ShellTab,
  YamlItem,
} from "@/routes/store/shell"
import { MemberLogs } from "@/routes/service/views"
import { Button } from "@zeabur-oss/design-system/components/button"
import { databaseKind } from "@/lib/place"

const route = getRouteApi("/projects/$project/databases/$engine/$name")

/** Dragonfly has no Backups tab. */
const tabsOf = (database: Database): readonly DatabaseTab[] =>
  backsUp(database.engine) ? databaseTabs : databaseTabs.filter((value) => value !== "backups")

const tabIcons: Record<DatabaseTab, Icon> = {
  overview: InfoIcon,
  logs: TextAlignLeftIcon,
  connection: PlugsConnectedIcon,
  backups: ArchiveIcon,
  files: FolderIcon,
  settings: GearSixIcon,
}

const tabLabel = {
  overview: "tab.overview",
  logs: "tab.logs",
  connection: "tab.connection",
  backups: "db.tab.backups",
  files: "tab.files",
  settings: "tab.settings",
} as const

export function DatabasePage() {
  const t = useT()
  const { project, engine, name } = route.useParams()
  const query = useQuery(databasesQuery(project))
  if (isUnread(query))
    return (
      <Column>
        <Problem error={query.error} what={t("db.title")} />
      </Column>
    )
  if (!query.data) return null
  const database = query.data.items.find((d) => databaseKind(d) === engine && d.name === name)
  if (!database)
    return (
      <Column>
        {query.data.errors.length > 0 ? (
          <UnreadKinds errors={query.data.errors} />
        ) : (
          <MissingIn project={project} title={t("db.notFound")} />
        )}
      </Column>
    )
  const operator = query.data.operators.find((o) => o.module === database.provider)
  return (
    <Body
      key={`${engine}/${name}`}
      project={project}
      database={database}
      operator={operator?.component ?? undefined}
      restartable={operator?.restart === true}
      updatedAt={query.dataUpdatedAt}
    />
  )
}

function Body({
  project,
  database,
  operator,
  restartable,
  updatedAt,
}: {
  project: string
  database: Database
  /** The component that installs the engine's operator and its backup plugin. */
  operator?: Schemas.ComponentRef
  restartable: boolean
  updatedAt: number
}) {
  const t = useT()
  const search = route.useSearch()
  const go = route.useNavigate()
  const tabs = tabsOf(database)
  const page = useStorePage(project, search.tab, tabs)
  const { tab, gates, unreadable, deleter, setTab, setPod, setPrevious, logsOf } = page
  const refusedPods = refusedAmong(unreadable, ["pods"])
  const about = databaseEventObjects(database)
  const events = useEventsAbout(project, about)
  const open = useOpenTerminal()
  const shell = (pod?: string) => open.database(project, database, pod)
  const restarter = usePlanner(project)
  const changeGate = gates("changeDatabases")
  const renaming = databaseRenaming(database)
  const kind = useStoreKind(<EngineVersion database={database} />, database)
  const restart = () =>
    restarter.plan({
      title: t("title.restart", database.name),
      changes: restartDatabase(database),
    })
  const planDelete = () =>
    deleter.plan({
      title: t("title.delete", database.kind, database.name),
      changes: deleteDatabase(database),
    })

  const entry = (id: DatabaseTab, render: () => ReactNode): ShellTab<DatabaseTab> => ({
    id,
    icon: tabIcons[id],
    label: t(id === "logs" ? page.logsLabel : tabLabel[id]),
    keepMounted: page.keepMounted(id),
    when: tabs.includes(id),
    render,
  })
  return (
    <StoreShell
      project={project}
      icon={<DatabaseIcon aria-hidden="true" className="size-5" />}
      renaming={renaming}
      state={<DatabaseState database={database} size="md" counts />}
      kind={kind}
      tab={tab}
      tabs={[
        entry("overview", () => (
          <DatabaseOverview
            project={project}
            database={database}
            events={events}
            onLogs={logsOf}
            onTab={setTab}
            onEvents={page.openEvents}
          />
        )),
        entry("logs", () => (
          <MemberLogs
            project={project}
            source={{
              name: database.name,
              pods: database.pods,
              containers: database.shell ? [database.shell.container] : [],
              shell,
            }}
            pod={search.pod}
            onPodChange={setPod}
            previous={search.previous}
            onPreviousChange={setPrevious}
            about={about}
            unreadable={unreadable}
            showsEvents={search.source === "events"}
            onSource={page.setSource}
          />
        )),
        entry("connection", () => <DatabaseConnection project={project} database={database} />),
        entry("backups", () => (
          <DatabaseBackups project={project} database={database} operator={operator} />
        )),
        entry("files", () =>
          !database.pods.length && refusedPods.length ? (
            <UnreadKinds errors={refusedPods} />
          ) : (
            <DatabaseFiles
              project={project}
              database={database}
              at={{
                pod: search.pod,
                container: search.container,
                path: search.path,
                file: search.file,
              }}
              onGo={(place) => void go({ to: ".", search: { tab: "files", ...place } })}
            />
          ),
        ),
        entry("settings", () => (
          <DatabaseSettings project={project} database={database} onDelete={planDelete} />
        )),
      ]}
      tabsLabel={t("db.tabs")}
      onTab={setTab}
      actions={
        <>
          {restartable ? (
            <>
              <GateTip gate={changeGate} className="max-sm:hidden">
                <Button variant="outline" size="sm" className="max-sm:hidden" onClick={restart}>
                  <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
                  {t("ops.restart")}
                </Button>
              </GateTip>
              <GateTip gate={changeGate} className="sm:hidden">
                <Button
                  variant="outline"
                  size="icon-sm"
                  className="sm:hidden"
                  aria-label={t("ops.restart")}
                  onClick={restart}
                >
                  <ArrowClockwiseIcon aria-hidden="true" />
                </Button>
              </GateTip>
            </>
          ) : null}
          <DatabaseMenu
            project={project}
            database={database}
            updatedAt={updatedAt}
            deleteGate={changeGate}
            onShell={() => shell(search.pod)}
            onDelete={planDelete}
          />
        </>
      }
    >
      {deleter.dialog}
      {restarter.dialog}
    </StoreShell>
  )
}

/** A dump through the person's own exec into the database's pod. */
function ExportItem({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const terminalGate = useGate(project, "openTerminal")
  const secretsGate = useGate(project, "readSecrets")
  const tool = exportTool[database.engine]
  if (!tool) return null
  // MOCO's dump reads moco-writable's password from its Secret.
  const gate = terminalGate.open && database.engine === "mysql" ? secretsGate : terminalGate
  return (
    <GatedMenuItem gate={gate} render={<a href={exportUrl(project, database)} download />}>
      <DownloadSimpleIcon aria-hidden="true" />
      <span className="flex min-w-0 flex-col">
        {t("db.export")}
        <span className="type-meta text-muted-foreground">{t("db.exportHint", tool)}</span>
      </span>
    </GatedMenuItem>
  )
}

/** The page's menu. A database Zeabur did not create can be copied, but not deleted or
 * exported. */
function DatabaseMenu({
  project,
  database,
  updatedAt,
  deleteGate,
  onShell,
  onDelete,
}: {
  project: string
  database: Database
  updatedAt: number
  deleteGate: Gate
  onShell: () => void
  onDelete: () => void
}) {
  const t = useT()
  const terminalGate = useGate(project, "openTerminal")
  const menu = { project, updatedAt, copy: `${database.resource}/${database.name}` }
  const terminal = (
    <GatedMenuItem gate={terminalGate} onClick={onShell}>
      <TerminalWindowIcon aria-hidden="true" />
      {t("tab.terminal")}
    </GatedMenuItem>
  )
  const yaml = <YamlItem project={project} root={databaseRef(database)} />
  if (database.unmanaged)
    return (
      <StoreMenu {...menu}>
        {terminal}
        {yaml}
      </StoreMenu>
    )
  return (
    <StoreMenu {...menu} deleteGate={deleteGate} deleteLabel={t("db.delete")} onDelete={onDelete}>
      {terminal}
      <ExportItem project={project} database={database} />
      {yaml}
    </StoreMenu>
  )
}
