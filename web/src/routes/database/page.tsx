// One database an operator runs, with a service's tabs: how it is and how to reach it, its
// members' logs, backups, events, and its settings with the operator's object as YAML.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import DatabaseIcon from "~icons/ph/database"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import GearSixIcon from "~icons/ph/gear-six"
import InfoIcon from "~icons/ph/info"
import FolderIcon from "~icons/ph/folder"
import ListBulletsIcon from "~icons/ph/list-bullets"
import TerminalWindowIcon from "~icons/ph/terminal-window"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { databasesQuery, projectQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { Ago, More } from "@/components/bits"
import { ConnectServices } from "@/components/connect"
import { Unusable } from "@/components/refused"
import { CopyText } from "@/components/copy-text"
import { DatabaseState } from "@/components/databases"
import { ReplicaCount, Started } from "@/components/pods"
import { useReveal } from "@/components/reveal"
import { CardRow, CardRows, RevealRow, Section, Warnings } from "@/components/store-detail"
import { Diagnoses } from "@/components/diagnoses"
import { GatedMenuItem, GateTip, useGate } from "@/components/gate"
import { useDraftPlanner, usePlanner } from "@/components/plan/planner"
import { Column, MissingIn } from "@/components/page"
import { Problem } from "@/components/problem"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { useStorage } from "@/components/storage-class"
import {
  useDatabaseFill,
  VolumeFullNote,
  VolumeUse,
  VolumeUseMissing,
} from "@/components/volume-use"
import { useQuantityFormat } from "@/lib/quantity"
import { openDatabaseShell } from "@/lib/dock"
import type { Icon } from "@/lib/icon"
import { isStalled } from "@/model/backup-standing"
import { workloadsOf } from "@/model/database-parts"
import {
  backupsOn,
  connectionUri,
  deleteDatabase,
  restartDatabase,
  backsUp,
  engineName,
  eventsOf,
  asksForBackups,
  exportTool,
  exportUrl,
  rseqNote,
  lastRun,
  amountsOf,
  serverContainer,
  storageFixed,
  type Database,
} from "@/model/databases"
import type { Gate } from "@/components/gate"
import { canGrow } from "@/model/storage"
import type { Event, Health } from "@/model/service"
import { useProjectEvents } from "@/routes/project/data"
import { Outside } from "@/routes/database/outside"
import { DatabaseBackups } from "@/routes/database/backups"
import { Restored } from "@/routes/database/restore"
import { DatabaseFiles } from "@/routes/database/files"
import { databaseRenaming, DatabaseSettings } from "@/routes/database/settings"
import { databaseTabs, type DatabaseTab } from "@/routes/search"
import {
  StoreMenu,
  StoreShell,
  useStoreKind,
  useStorePage,
  type ShellTab,
} from "@/routes/store/shell"
import { Events, MemberLogs } from "@/routes/service/views"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  SummaryCard,
  SummaryCardAside,
  SummaryCardFact,
  SummaryCardFacts,
  SummaryCardMain,
  SummaryCardWord,
} from "@zeabur-oss/design-system/components/summary-card"
import { claimObjectLink, databaseKind } from "@/lib/place"

const route = getRouteApi("/projects/$project/databases/$engine/$name")

/** Dragonfly has no Backups tab. */
const tabsOf = (database: Database) =>
  backsUp(database.engine) ? databaseTabs : databaseTabs.filter((value) => value !== "backups")

const tabIcons: Record<DatabaseTab, Icon> = {
  overview: InfoIcon,
  logs: TextAlignLeftIcon,
  backups: ArchiveIcon,
  files: FolderIcon,
  events: ListBulletsIcon,
  settings: GearSixIcon,
}

const tabLabel = {
  overview: "tab.overview",
  logs: "tab.logs",
  backups: "db.tab.backups",
  files: "tab.files",
  events: "tab.events",
  settings: "tab.settings",
} as const

const outcomeHealth: Record<Schemas.BackupOutcome, Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
}

export function DatabasePage() {
  const t = useT()
  const { project, engine, name } = route.useParams()
  const query = useQuery(databasesQuery(project))
  if (query.error)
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
        <MissingIn project={project} title={t("db.notFound")} />
      </Column>
    )
  const operator = query.data.operators.find((o) => o.module === database.provider)
  return (
    <Body
      project={project}
      database={database}
      operator={operator?.component ?? undefined}
      restartable={operator?.restart === true}
      updatedAt={query.dataUpdatedAt}
      failed={query.isRefetchError}
    />
  )
}

function Body({
  project,
  database,
  operator,
  restartable,
  updatedAt,
  failed,
}: {
  project: string
  database: Database
  /** The component that installs the engine's operator and its backup plugin. */
  operator?: Schemas.ComponentRef
  restartable: boolean
  updatedAt: number
  failed: boolean
}) {
  const t = useT()
  const search = route.useSearch()
  const go = route.useNavigate()
  const { tab, shown, gates, unreadable, deleter, setTab, setPod, setPrevious, setMode, logsOf } =
    useStorePage(project, search.tab, tabsOf(database))
  const events = eventsOf(useProjectEvents(project), database)
  const shell = (pod?: string) => openDatabaseShell(project, database, pod)
  const terminalGate = gates("openTerminal")
  const restarter = usePlanner(project)
  const changeGate = gates("changeDatabases")
  const renaming = databaseRenaming(database)
  const kind = useStoreKind(
    `${engineName(database.engine)}${database.version ? ` ${database.version}` : ""}`,
    database,
  )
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
    label: t(tabLabel[id]),
    when: shown.includes(id),
    render,
  })
  return (
    <StoreShell
      project={project}
      icon={<DatabaseIcon aria-hidden="true" className="size-5" />}
      renaming={renaming}
      state={<DatabaseState database={database} size="md" counts />}
      kind={kind}
      created={database.createdAt}
      updatedAt={updatedAt}
      failed={failed}
      tab={tab}
      tabs={[
        entry("overview", () => (
          <Overview
            project={project}
            database={database}
            events={events}
            onEvents={() => setTab("events")}
            onLogs={logsOf}
            onSettings={() => setTab("settings")}
          />
        )),
        entry("logs", () => (
          <MemberLogs
            project={project}
            source={{
              name: database.name,
              pods: database.pods,
              containers: [serverContainer[database.engine]],
              shell,
            }}
            pod={search.pod}
            onPodChange={setPod}
            previous={search.previous}
            onPreviousChange={setPrevious}
          />
        )),
        entry("backups", () => (
          <DatabaseBackups project={project} database={database} operator={operator} />
        )),
        entry("files", () => (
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
        )),
        entry("events", () => (
          <Events events={events} pod={search.pod} unreadable={unreadable} onPod={setPod} />
        )),
        entry("settings", () => (
          <DatabaseSettings
            project={project}
            database={database}
            mode={search.mode}
            onMode={setMode}
          />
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
          <GateTip gate={terminalGate} className="max-sm:hidden">
            <Button
              variant="outline"
              size="sm"
              className="max-sm:hidden"
              onClick={() => shell(search.pod)}
            >
              <TerminalWindowIcon aria-hidden="true" data-icon="inline-start" />
              {t("tab.terminal")}
            </Button>
          </GateTip>
          <GateTip gate={terminalGate} className="sm:hidden">
            <Button
              variant="outline"
              size="icon-sm"
              className="sm:hidden"
              aria-label={t("tab.terminal")}
              onClick={() => shell(search.pod)}
            >
              <TerminalWindowIcon aria-hidden="true" />
            </Button>
          </GateTip>
          <DatabaseMenu
            project={project}
            database={database}
            deleteGate={changeGate}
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

function LastBackup({ database }: { database: Database }) {
  const t = useT()
  const run = lastRun(database)
  if (!run)
    return (
      <span className="text-muted-foreground">
        {backupsOn(database) ? t("db.backup.noRun") : t("db.backup.none")}
      </span>
    )
  const stalled = isStalled(database, run)
  return (
    <>
      <StatusPill health={stalled ? "warn" : outcomeHealth[run.outcome]} size="sm">
        {stalled ? t("db.backup.stalled") : t(`backups.${run.outcome}`)}
      </StatusPill>
      <Ago iso={run.finishedAt ?? run.startedAt} />
    </>
  )
}

function storageOf(database: Database, amount: (raw: string, dimension: "bytes") => string) {
  if (!database.storage) return "—"
  const each = amount(database.storage, "bytes")
  return database.members > 1 ? `${database.members} × ${each}` : each
}

/** The newest warnings, as a service's overview shows them, and the way to all events. */
function Overview({
  project,
  database,
  events,
  onEvents,
  onLogs,
  onSettings,
}: {
  project: string
  database: Database
  events: Event[]
  onEvents: () => void
  onLogs: (pod: string) => void
  onSettings: () => void
}) {
  const t = useT()
  return (
    <div className="flex flex-col gap-7">
      <Restored project={project} database={database} />
      <SummaryCard>
        <SummaryCardMain>
          <div className="flex items-center gap-x-3">
            <SummaryCardWord>{t("pod.pods")}</SummaryCardWord>
            <ReplicaCount
              project={project}
              pods={database.pods}
              ready={database.ready}
              desired={database.members}
              primary={database.primary}
              onLogs={onLogs}
            >
              <More onClick={onSettings}>{t("overview.replicaSettings")}</More>
            </ReplicaCount>
          </div>
          <Started pods={database.pods} created={database.createdAt} />
          <SummaryCardFacts>
            <SummaryCardFact label={t("db.fact.version")}>
              <span className="truncate" translate="no" title={database.image ?? undefined}>
                {database.version ?? "—"}
              </span>
            </SummaryCardFact>
            <SummaryCardFact label={t("db.fact.storage")} className="items-start">
              <Storage project={project} database={database} />
            </SummaryCardFact>
            <SummaryCardFact label={t("db.fact.reserved")}>
              <Reserved database={database} />
            </SummaryCardFact>
            <SummaryCardFact label={t("db.backup.last")}>
              <LastBackup database={database} />
            </SummaryCardFact>
          </SummaryCardFacts>
        </SummaryCardMain>
        {database.message && database.status.word !== "ready" ? (
          <SummaryCardAside>
            <p className="type-meta text-muted-foreground">{t("db.fact.operator")}</p>
            <p className="text-sm wrap-anywhere">{database.message}</p>
          </SummaryCardAside>
        ) : null}
      </SummaryCard>
      <Unusable errors={[...(database.errors ?? []), ...(database.backups.errors ?? [])]} />
      <Cautions project={project} database={database} />
      <Warnings events={events} onEvents={onEvents} />
      <Connection project={project} database={database} />
      <Outside project={project} database={database} />
    </div>
  )
}

/** What the disks hold beside their size: a disk that fills up stops the database. */
function Storage({ project, database }: { project: string; database: Database }) {
  const storage = useStorage(project)
  const { fill, missing } = useDatabaseFill(project, database.claims)
  return (
    <span className="flex min-w-0 flex-1 flex-col items-start gap-1">
      <StorageSize project={project} database={database} />
      {fill ? (
        <>
          <VolumeUse fill={fill} className="w-full max-w-64" />
          <VolumeFullNote
            fill={fill}
            grows={!storageFixed(database.engine) && canGrow(storage, database.storageClass)}
          />
        </>
      ) : null}
      <VolumeUseMissing reason={missing} />
    </span>
  )
}

/** The storage each replica has, linked to its volume, or to the objects of the database when
 * it has several. */
function StorageSize({ project, database }: { project: string; database: Database }) {
  const { amount } = useQuantityFormat()
  const text = storageOf(database, amount)
  const [claim, ...more] = database.claims
  if (!claim) return <span translate="no">{text}</span>
  const link =
    more.length > 0
      ? {
          to: "/projects/$project/objects" as const,
          params: { project },
          search: { q: database.name },
        }
      : claimObjectLink(project, claim)
  return (
    <Link
      {...link}
      translate="no"
      className="underline decoration-rule underline-offset-2 hover:decoration-current"
    >
      {text}
    </Link>
  )
}

/** The page's menu. A database Zeabur did not create can be copied, but not deleted or
 * exported. */
function DatabaseMenu({
  project,
  database,
  deleteGate,
  onDelete,
}: {
  project: string
  database: Database
  deleteGate: Gate
  onDelete: () => void
}) {
  const t = useT()
  const copy = `${database.resource}/${database.name}`
  if (database.unmanaged) return <StoreMenu copy={copy} />
  return (
    <StoreMenu copy={copy} deleteGate={deleteGate} deleteLabel={t("db.delete")} onDelete={onDelete}>
      <ExportItem project={project} database={database} />
    </StoreMenu>
  )
}

/** Warnings about this database and the services under it. */
function Cautions({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const whole = useQuery(projectQuery(project)).data
  const troubled = whole
    ? workloadsOf(database, whole).find((s) => (s.diagnoses?.length ?? 0) > 0)
    : undefined
  return (
    <>
      {database.members === 1 ? (
        <Alert variant="warn">
          <WarningIcon aria-hidden="true" />
          <AlertDescription>{t("db.noRedundancy", !asksForBackups(database))}</AlertDescription>
        </Alert>
      ) : null}
      {troubled ? (
        <Diagnoses diagnoses={troubled.diagnoses} service={troubled} project={project} />
      ) : null}
      <RseqNote project={project} database={database} />
      {database.engine === "dragonfly" && !database.app ? (
        <Alert variant="warn">
          <WarningIcon aria-hidden="true" />
          <AlertDescription>{t("db.noAuth", engineName(database.engine))}</AlertDescription>
        </Alert>
      ) : null}
    </>
  )
}

/** MongoDB 8, which needs per-thread caches to start on some kernels. */
function RseqNote({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const planner = useDraftPlanner(project)
  const note = rseqNote(database)
  if (!note) return null
  if (note === "set")
    return (
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>{t("db.rseq.set")}</AlertDescription>
      </Alert>
    )
  return (
    <>
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>
          <p>{t("db.rseq.missing")}</p>
          <GateTip gate={gate}>
            <Button
              variant="outline"
              size="sm"
              onClick={() =>
                planner.ask(zeabur.planPerThreadCaches(project, database.engine, database.name), {
                  title: t("db.rseq.plan", database.name),
                  summary: {
                    lines: [t("db.rseq.said", database.name)],
                    action: t("db.rseq.fix"),
                  },
                })
              }
            >
              {t("db.rseq.fix")}
            </Button>
          </GateTip>
        </AlertDescription>
      </Alert>
      {planner.dialog}
    </>
  )
}

function Connection({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const c = database.connection
  const revealed = useReveal(project, c.secretName)
  const secret = revealed.secret
  const password = secret?.values?.[c.passwordKey]?.value
  const username =
    c.username ?? (c.usernameKey ? secret?.values?.[c.usernameKey]?.value : undefined)
  const uri = connectionUri({ ...database, connection: { ...c, username } }, password)
  const mono = (text: string) => (
    <span className="min-w-0 truncate type-mono" translate="no">
      {text}
    </span>
  )
  return (
    <Section id="db-connect" title={t("db.connect")}>
      <ConnectServices project={project} database={database} />
      <p className="type-meta text-muted-foreground">{t("db.inCluster")}</p>
      <NoAppDatabase database={database} />
      <CardRows>
        <CardRow label={t("db.host")}>
          {mono(c.host)}
          <CopyText value={() => c.host} label={t("common.copy")} />
        </CardRow>
        <CardRow label={t("db.port")}>{mono(String(c.port))}</CardRow>
        {c.database ? <CardRow label={t("db.database")}>{mono(c.database)}</CardRow> : null}
        <UsernameRow connection={c}>
          {username ? mono(username) : <InSecret secret={c.secretName} />}
        </UsernameRow>
        <RevealRow label={t("db.password")} value={password} reveal={revealed} />
        <CardRow label={t("db.uri")}>
          {mono(uri)}
          <CopyText value={() => uri} label={t("common.copy")} />
        </CardRow>
      </CardRows>
      {secret?.problem ? <Problem problem={secret.problem} what={c.secretName} /> : null}
    </Section>
  )
}

/** A MOCO cluster made outside Zeabur has no app database. */
function NoAppDatabase({ database }: { database: Database }) {
  const t = useT()
  if (database.engine !== "mysql" || database.connection.database) return null
  return <p className="type-meta text-muted-foreground">{t("db.noDatabase")}</p>
}

/** Dragonfly has no username to show. */
function UsernameRow({
  connection,
  children,
}: {
  connection: Database["connection"]
  children: ReactNode
}) {
  const t = useT()
  if (!connection.username && !connection.usernameKey) return null
  return <CardRow label={t("db.username")}>{children}</CardRow>
}

function InSecret({ secret }: { secret: string }) {
  const t = useT()
  return <span className="type-meta text-muted-foreground">{t("db.inSecret", secret)}</span>
}

/** The CPU and memory each member reserves, as its object asks. */
function Reserved({ database }: { database: Database }) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const { cpuRequest, memoryRequest } = amountsOf(database)
  const shown = [
    cpuRequest && amount(cpuRequest, "cpu"),
    memoryRequest && amount(memoryRequest, "bytes"),
  ].filter(Boolean)
  return shown.length > 0 ? shown.join(t("common.sep")) : "—"
}
