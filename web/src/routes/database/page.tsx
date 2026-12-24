// One database an operator runs, with a service's tabs: how it is and how to reach it, its
// members' logs, backups, events, and its settings with the operator's object as YAML.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import DatabaseIcon from "~icons/ph/database"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import GearSixIcon from "~icons/ph/gear-six"
import InfoIcon from "~icons/ph/info"
import ListBulletsIcon from "~icons/ph/list-bullets"
import TerminalWindowIcon from "~icons/ph/terminal-window"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { databasesQuery, objectQuery, objectsQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { Ago } from "@/components/bits"
import { InstallAlert } from "@/components/install-alert"
import { CoverageRow, POINTS_SHOWN, PointList, useBackups } from "@/components/backups"
import { DocsLink } from "@/components/docs-link"
import { DatabaseState } from "@/components/databases"
import { CardRow, CardRows, CardSection } from "@/components/store-detail"
import { FormField, NumberInput } from "@/components/form-field"
import { GatedMenuItem, GateTip, useGate } from "@/components/gate"
import { useDraftPlanner, usePlanner } from "@/components/plan/planner"
import { useNow } from "@/lib/page-visible"
import { Column, MissingIn } from "@/components/page"
import { Problem } from "@/components/problem"
import { BackupTimeField, S3Fields } from "@/components/s3-fields"
import { Schedule } from "@/components/schedule"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { openDatabaseShell } from "@/lib/dock"
import type { Icon } from "@/lib/icon"
import {
  backupsForm,
  backupsOn,
  canBackUpNow,
  deleteDatabase,
  restartDatabase,
  backupsSummary,
  backUpNowSummary,
  backsUp,
  backupsNotes,
  currentTarget,
  ownBackups,
  regionInSecret,
  turnOffSummary,
  backupKeys,
  daysOf,
  engineName,
  eventsOf,
  backupFieldsUnknown,
  backupNames,
  exportTool,
  exportUrl,
  fixedFolder,
  keepsEverything,
  isStalled,
  removeBackupSummary,
  newBackupTarget,
  serverContainer,
  targetProblems,
  type BackupTarget,
  type Database,
} from "@/model/databases"
import type { Gate } from "@/components/gate"
import { useProjectEvents } from "@/routes/project/data"
import { FormButtons } from "@/routes/cluster/section"
import { DatabaseOverview } from "@/routes/database/overview"
import { Restore } from "@/routes/database/restore"
import { DatabaseSettings } from "@/routes/database/settings"
import { databaseTabs, type DatabaseTab } from "@/routes/search"
import { StoreMenu, StoreShell, useStorePage, type ShellTab } from "@/routes/store/shell"
import { Events, MemberLogs } from "@/routes/service/views"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { databaseKind } from "@/lib/place"

const route = getRouteApi("/projects/$project/databases/$engine/$name")

/** Dragonfly has no Backups tab. */
const tabsOf = (database: Database) =>
  backsUp(database.engine) ? databaseTabs : databaseTabs.filter((value) => value !== "backups")

const tabIcons: Record<DatabaseTab, Icon> = {
  overview: InfoIcon,
  logs: TextAlignLeftIcon,
  backups: ArchiveIcon,
  events: ListBulletsIcon,
  settings: GearSixIcon,
}

const tabLabel = {
  overview: "tab.overview",
  logs: "tab.logs",
  backups: "db.tab.backups",
  events: "tab.events",
  settings: "tab.settings",
} as const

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
      backupsReadable={operator !== undefined && !operator.backupsError}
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
  backupsReadable,
  operator,
  restartable,
  updatedAt,
  failed,
}: {
  project: string
  database: Database
  backupsReadable: boolean
  /** The component that installs the engine's operator and its backup plugin. */
  operator?: Schemas.ComponentRef
  restartable: boolean
  updatedAt: number
  failed: boolean
}) {
  const t = useT()
  const search = route.useSearch()
  const { tab, shown, gates, unreadable, deleter, setTab, setPod, setPrevious, setMode, logsOf } =
    useStorePage(project, search.tab, tabsOf(database))
  const events = eventsOf(useProjectEvents(project), database)
  const shell = (pod?: string) => openDatabaseShell(project, database, pod)
  const terminalGate = gates("openTerminal")
  const restarter = usePlanner(project)
  const changeGate = gates("changeDatabases")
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
      name={database.name}
      state={<DatabaseState database={database} size="md" counts />}
      kind={`${engineName(database.engine)}${database.version ? ` ${database.version}` : ""}`}
      created={database.createdAt}
      updatedAt={updatedAt}
      failed={failed}
      tab={tab}
      tabs={[
        entry("overview", () => (
          <DatabaseOverview
            project={project}
            database={database}
            events={events}
            onLogs={logsOf}
            onTab={setTab}
            backupsReadable={backupsReadable}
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
          <Backups
            project={project}
            database={database}
            readable={backupsReadable}
            operator={operator}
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
          {backupsOn(database) ? <BackUpNow project={project} database={database} /> : null}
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

function BackUpNow({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "backUpDatabases")
  const starting = !database.backups.ready
  const reason = database.backups.archiveFailure
    ? t("db.backup.archiveFailing")
    : starting
      ? t("db.backup.starting")
      : undefined
  if (!canBackUpNow(database.engine)) return null
  const plan = () =>
    planner.ask(zeabur.planDatabaseBackupNow(project, database.engine, database.name), {
      title: t("db.backup.planNow", database.name),
      summary: backUpNowSummary(t, database),
    })
  return (
    <>
      {starting ? (
        <span id="db-backups-starting" className="type-meta text-muted-foreground max-sm:hidden">
          {reason}
        </span>
      ) : null}
      <GateTip gate={gate} className="max-sm:hidden">
        <Button
          variant="outline"
          size="sm"
          className="max-sm:hidden"
          disabled={starting}
          aria-describedby={starting ? "db-backups-starting" : undefined}
          onClick={plan}
        >
          <ArchiveIcon aria-hidden="true" data-icon="inline-start" />
          {t("db.backup.now")}
        </Button>
      </GateTip>
      <GateTip gate={gate} className="sm:hidden">
        <Button
          variant="outline"
          size="icon-sm"
          className="sm:hidden"
          disabled={starting}
          aria-label={t("db.backup.now")}
          title={reason}
          onClick={plan}
        >
          <ArchiveIcon aria-hidden="true" />
        </Button>
      </GateTip>
      {planner.dialog}
    </>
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

function Backups({
  project,
  database,
  readable,
  operator,
}: {
  project: string
  database: Database
  readable: boolean
  operator?: Schemas.ComponentRef
}) {
  const t = useT()
  const unknown = backupFieldsUnknown(database)
  const pluginMissing = database.engine === "postgresql" && !readable && operator
  if (database.unmanaged)
    return (
      <Alert>
        <InfoIcon aria-hidden="true" />
        <AlertDescription>{t("db.backup.unmanaged")}</AlertDescription>
      </Alert>
    )
  return (
    <div className="flex flex-col gap-7">
      {pluginMissing ? (
        <InstallAlert
          variant="warn"
          icon={<WarningIcon aria-hidden="true" />}
          text={t("db.backup.pluginMissing")}
          components={[operator]}
        />
      ) : null}
      <ArchiveFailure failure={database.backups.archiveFailure} />
      <BackupSetup project={project} database={database} pluginMissing={Boolean(pluginMissing)} />
      <Runs project={project} database={database} />
      {unknown ? null : (
        <CardSection id="db-restore" title={t("db.restore.action")}>
          <Restore project={project} database={database} />
        </CardSection>
      )}
    </div>
  )
}

/** The setup form, or the target in use; a warning while the backup fields are unknown. */
function BackupSetup({
  project,
  database,
  pluginMissing,
}: {
  project: string
  database: Database
  pluginMissing: boolean
}) {
  const t = useT()
  if (backupFieldsUnknown(database))
    return (
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>{t("db.backup.unknown")}</AlertDescription>
      </Alert>
    )
  if (backupsOn(database) && database.backups.store)
    return <Target project={project} database={database} />
  return pluginMissing ? null : <SetUp project={project} database={database} />
}

/** Why the write-ahead log does not reach the backup destination, in the operator's words. */
function ArchiveFailure({ failure }: { failure: Database["backups"]["archiveFailure"] }) {
  const t = useT()
  if (!failure) return null
  return (
    <Alert variant="destructive" role="alert">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>
        <p>{t("db.backup.archiveFailed")}</p>
        {failure.message ? (
          <p className="type-mono wrap-anywhere" translate="no">
            {failure.message}
          </p>
        ) : null}
        {failure.destination ? (
          <p className="wrap-anywhere">
            <span className="type-meta">{t("db.backup.destination")}</span>{" "}
            <span className="type-mono" translate="no">
              {failure.destination}
            </span>
          </p>
        ) : null}
        <p className="type-meta">{t("db.backup.archiveHint")}</p>
        {failure.since ? (
          <p className="type-meta">
            {t("db.backup.archiveSince")} <Ago iso={failure.since} />
          </p>
        ) : null}
      </AlertDescription>
    </Alert>
  )
}

/** How long the destination keeps backups, as each operator counts it. */
function useRetention(database: Database) {
  const t = useT()
  const retention = database.backups.store?.retention
  if (!retention) return keepsEverything(database.engine) ? t("db.backup.keepsEverything") : "—"
  if (database.engine === "mongodb") return t("db.backup.retentionCount", retention)
  const days = daysOf(retention)
  return days === undefined ? retention : t("db.backup.retentionDays", days)
}

function Target({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const [editing, setEditing] = useState(false)
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "changeDatabases")
  const store = database.backups.store
  if (!store) return null
  const turnOff = () =>
    planner.ask(zeabur.planStopDatabaseBackups(project, database.engine, database.name), {
      title: t("db.backup.planOff", database.name),
      summary: turnOffSummary(t, database),
    })
  return (
    <CardSection
      id="db-target"
      title={t("db.backup.destination")}
      action={
        ownBackups(database) && !editing ? (
          <div className="flex gap-2">
            <GateTip gate={gate}>
              <Button size="xs" variant="ghost" onClick={turnOff}>
                {t("db.backup.turnOff")}
              </Button>
            </GateTip>
            <GateTip gate={gate}>
              <Button size="xs" variant="outline" onClick={() => setEditing(true)}>
                {t("db.backup.edit")}
              </Button>
            </GateTip>
          </div>
        ) : null
      }
    >
      {editing ? (
        <BackupForm project={project} database={database} onCancel={() => setEditing(false)} />
      ) : (
        <TargetRows project={project} database={database} store={store} />
      )}
      {planner.dialog}
    </CardSection>
  )
}

function TargetRows({
  project,
  database,
  store,
}: {
  project: string
  database: Database
  store: NonNullable<Database["backups"]["store"]>
}) {
  const t = useT()
  const retention = useRetention(database)
  const note = database.engine === "postgresql" ? "db.backup.walNote" : undefined
  return (
    <>
      <CardRows>
        <CardRow label={t("db.backup.destination")}>
          <span className="min-w-0 truncate type-mono" translate="no">
            {store.destination ?? store.name}
          </span>
        </CardRow>
        {store.endpoint ? (
          <CardRow label={t("db.backup.endpointFact")}>
            <span className="min-w-0 truncate type-mono" translate="no">
              {store.endpoint}
            </span>
          </CardRow>
        ) : null}
        <CardRow label={t("db.backup.schedule")}>
          {database.backups.schedules.length === 0 ? (
            <span className="text-muted-foreground">{t("db.backup.unscheduled")}</span>
          ) : (
            database.backups.schedules.map((s) => (
              <span key={s.name} className="flex items-center gap-2">
                <Schedule cron={s.cron} />
                {s.paused ? (
                  <StatusPill health="idle" size="sm" dot={false}>
                    {t("backups.paused")}
                  </StatusPill>
                ) : null}
              </span>
            ))
          )}
        </CardRow>
        <CardRow label={t("db.backup.retention")}>{retention}</CardRow>
        <KeysFrom
          project={project}
          secret={store.secretName ?? backupNames(database.name).secret}
        />
      </CardRows>
      {note ? <p className="type-meta text-muted-foreground">{t(note)}</p> : null}
    </>
  )
}

/** The S3 destination the keys were copied from, when they were. */
function KeysFrom({ project, secret }: { project: string; secret: string }) {
  const t = useT()
  const from = useBackups(project).data?.keysFrom[secret]
  return from ? (
    <CardRow label={t("clusterBackups.kube.keys")}>{t("s3d.from", from)}</CardRow>
  ) : null
}

/** The database's state and its own backups, as a volume's card shows its own. */
function Runs({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "backUpDatabases")
  const now = useNow(60_000)
  const coverage = useBackups(project).data?.coverage.find(
    (c) =>
      c.target.kind === "database" &&
      c.target.name === database.name &&
      c.target.engine === database.engine,
  )
  if (!coverage) return null
  const schedule = database.backups.schedules.find((s) => !s.paused && !s.error)
  return (
    <CardSection id="db-runs" title={t("db.backup.runs")}>
      <ul className="flex flex-col">
        <CoverageRow
          coverage={coverage}
          detail={schedule ? <Schedule cron={schedule.cron} /> : undefined}
        />
      </ul>
      <PointList
        points={coverage.points.slice(0, POINTS_SHOWN)}
        stalled={(r) => isStalled(database, r, now)}
        action={(r) =>
          isStalled(database, r, now) ? (
            <GateTip gate={gate}>
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  planner.ask(
                    zeabur.planRemoveDatabaseBackup(
                      project,
                      database.engine,
                      database.name,
                      r.name,
                    ),
                    {
                      title: t("db.backup.removeTitle", r.name),
                      summary: removeBackupSummary(t, r),
                    },
                  )
                }
              >
                {t("db.backup.remove")}
              </Button>
            </GateTip>
          ) : null
        }
      />
      {planner.dialog}
    </CardSection>
  )
}

function SetUp({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const store = database.backups.store
  return (
    <CardSection id="db-setup" title={t("db.backup.setUp")}>
      <div className="flex flex-col gap-1.5">
        {store && ownBackups(database) ? (
          <p className="text-sm text-muted-foreground">{t("db.backup.offBody")}</p>
        ) : (
          <>
            {store ? (
              <p className="type-meta text-muted-foreground">
                {t("db.backup.storeIdle", store.name)}
              </p>
            ) : null}
            <p className="text-sm text-muted-foreground">{t("db.backup.setUpBody")}</p>
          </>
        )}
        <DocsLink page="cluster/s3-destinations">{t("db.backup.getBucket")}</DocsLink>
      </div>
      <BackupForm project={project} database={database} />
    </CardSection>
  )
}

/** Sets up backups, or changes them. A form for changes starts as the backups are, without
 * the keys. */
function BackupForm({
  project,
  database,
  onCancel,
}: {
  project: string
  database: Database
  onCancel?: () => void
}) {
  const t = useT()
  const [target, setTarget] = useState<BackupTarget>(() =>
    ownBackups(database) ? currentTarget(database) : newBackupTarget(),
  )
  const [tried, setTried] = useState(false)
  const planner = useDraftPlanner(project, onCancel)
  const gate = useGate(project, "changeDatabases")
  const secret = backupNames(database.name).secret
  const saved = useQuery({
    ...objectQuery(project, {
      group: "",
      version: "v1",
      resource: "secrets",
      name: secret,
    }),
    retry: false,
  }).data
  const secrets = useQuery(objectsQuery(project, { kinds: ["core/secrets"] })).data
  const { keysExist, regionSaved } = backupKeys(database, saved?.secretData ?? undefined, secrets)
  const problems = targetProblems(target, keysExist)
  const review = () => {
    setTried(true)
    if (problems.length > 0) return
    planner.ask(
      zeabur.planDatabaseBackups(
        project,
        database.engine,
        database.name,
        backupsForm(target, keysExist),
      ),
      {
        title: t(backupsOn(database) ? "db.backup.planEdit" : "db.backup.plan", database.name),
        summary: backupsSummary(t, database, target, keysExist),
        notes: backupsNotes(t, database, target),
      },
    )
  }
  const set = (patch: Partial<BackupTarget>) => setTarget((v) => ({ ...v, ...patch }))
  const error = (problem: (typeof problems)[number]) =>
    tried && problems.includes(problem) ? [t(`db.backup.problem.${problem}`)] : []
  return (
    <>
      <form
        className="flex flex-col gap-4 rounded-xl border border-main bg-card p-5"
        onSubmit={(event) => {
          event.preventDefault()
          review()
        }}
      >
        <S3Fields
          target={target}
          set={set}
          errors={error}
          folder={fixedFolder(database.engine) ? undefined : database.name}
          folderHint={t("db.backup.pathHint")}
          keysHint={keysExist ? t("db.backup.keepKeys", secret) : undefined}
          regionHint={
            regionSaved && regionInSecret(database.engine) ? t("db.backup.keepRegion") : undefined
          }
        >
          <BackupTimeField value={target.time} onChange={(time) => set({ time })} />
          {keepsEverything(database.engine) ? null : (
            <FormField label={t("db.backup.keep")} errors={error("keep")}>
              <NumberInput
                size="sm"
                value={target.keepDays}
                onValue={(keepDays) => set({ keepDays })}
              />
            </FormField>
          )}
        </S3Fields>
        <FormNotes project={project} database={database} />
        <FormButtons gate={gate} onCancel={onCancel} />
      </form>
      {planner.dialog}
    </>
  )
}

function FormNotes({ project, database }: { project: string; database: Database }) {
  const t = useT()
  return (
    <>
      {fixedFolder(database.engine) ? (
        <p className="type-meta text-muted-foreground">
          {t("db.backup.fixedFolder", `moco/${project}/${database.name}`)}
        </p>
      ) : null}
      {keepsEverything(database.engine) ? (
        <p className="type-meta text-muted-foreground">{t("db.backup.keepsEverything")}</p>
      ) : null}
    </>
  )
}
