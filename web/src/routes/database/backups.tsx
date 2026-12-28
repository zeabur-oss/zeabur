// A database's Backups tab: how far back it can be restored, its backups, and what a restore left
// to do.
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import CaretRightIcon from "~icons/ph/caret-right"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { ActButton, type Act } from "@/components/act"
import { More } from "@/components/bits"
import { EmptyLine, EmptyPage } from "@/components/empty-page"
import { GateTip, useGate } from "@/components/gate"
import { InstallAlert } from "@/components/install-alert"
import { ListRow } from "@/components/list-row"
import { useDraftPlanner } from "@/components/plan/planner"
import { UnreadKinds } from "@/components/refused"
import { Schedule } from "@/components/schedule"
import { useI18n, useT } from "@/i18n"
import { backupTimeOf, browserOffset, localWords, timeWords } from "@/lib/backup-time"
import { capitalized, formatDayTime } from "@/lib/format"
import { isRefused } from "@/lib/status"
import { timeZoneChoice } from "@/lib/stores"
import { backupStanding, isStalled } from "@/model/backup-standing"
import {
  backUpNowSummary,
  backupFieldsUnknown,
  backupsOn,
  daysOf,
  keepsEverything,
  ownBackups,
  removeBackupSummary,
  type BackupTarget,
  type Database,
} from "@/model/databases"
import { earlierPlace, restorePoints } from "@/model/database-restore"
import {
  BackupSettings,
  useFirstTarget,
  useKeysFrom,
  useStartBackups,
} from "@/routes/database/backup-settings"
import { RestoreRows } from "@/components/restore-rows"
import { DatabaseRestore, DatabaseRestores } from "@/routes/database/restore"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Container } from "@zeabur-oss/design-system/components/container"
import {
  SummaryCardSince,
  SummaryCardStatus,
  SummaryCardWord,
} from "@zeabur-oss/design-system/components/summary-card"

/** The backups the list opens with. */
const SHOWN = 7

type Open = { drawer: "settings" } | { drawer: "restore"; backup?: string }

type FirstTarget = ReturnType<typeof useFirstTarget>

interface TabProps {
  project: string
  database: Database
  onOpen: (open: Open) => void
}

export function DatabaseBackups({
  all,
  project,
  database,
  operator,
}: {
  project: string
  database: Database
  all: Database[]
  /** The component that installs the engine's operator and what takes its backups. */
  operator?: Schemas.ComponentRef
}) {
  const t = useT()
  const [open, setOpen] = useState<Open | undefined>(undefined)
  const close = () => setOpen(undefined)
  if (database.unmanaged)
    return (
      <EmptyPage
        icon={ArchiveIcon}
        title={t("db.backup.unmanagedTitle")}
        text={t("db.backup.unmanaged")}
      />
    )
  const props = { project, database, onOpen: setOpen }
  return (
    <div className="flex flex-col gap-5">
      <RestoreRows>
        <DatabaseRestores all={all} project={project} database={database} />
      </RestoreRows>
      {database.backups.standing.state === "notInstalled" && operator ? (
        <InstallAlert
          variant="warn"
          icon={<WarningIcon aria-hidden="true" />}
          text={t("db.backup.pluginMissing")}
          components={[operator]}
        />
      ) : null}
      <UnreadKinds errors={database.backups.standing.errors ?? []} />
      <Standing {...props} />
      <Runs {...props} />
      {open?.drawer === "settings" ? (
        <BackupSettings project={project} database={database} onClose={close} />
      ) : null}
      {open?.drawer === "restore" ? (
        <DatabaseRestore
          project={project}
          database={database}
          start={open.backup}
          onClose={close}
        />
      ) : null}
    </div>
  )
}

function Standing(props: TabProps) {
  const { t, locale } = useI18n()
  const { project, database } = props
  const { tone, headline, outlook } = backupStanding(t, database, (iso) =>
    formatDayTime(iso, locale),
  )
  const start = useFirstTarget(database)
  const on = backupsOn(database)
  return (
    <section
      aria-label={t("db.tab.backups")}
      className="overflow-hidden rounded-lg border border-main bg-card"
    >
      <div className="flex flex-wrap items-start justify-between gap-x-6 gap-y-4 px-5 py-5">
        <div className="min-w-0 flex-1 basis-60">
          <SummaryCardStatus tone={tone}>
            <SummaryCardWord>{headline}</SummaryCardWord>
          </SummaryCardStatus>
          <SummaryCardSince>{outlook}</SummaryCardSince>
        </div>
        <Actions {...props} start={start} />
      </div>
      {backupFieldsUnknown(database) ? null : (
        <dl className="divide-y divide-main border-t border-main empty:hidden">
          {on ? (
            <CurrentFacts project={project} database={database} />
          ) : startable(database) ? (
            <StartFacts database={database} start={start} />
          ) : null}
        </dl>
      )}
    </section>
  )
}

function Actions({ project, database, onOpen, start }: TabProps & { start: FirstTarget }) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const settings = () => onOpen({ drawer: "settings" })
  return (
    <div className="flex flex-wrap items-center gap-2">
      {database.backups.standing.restorableTo ? (
        <GateTip gate={gate}>
          <Button variant="secondary" onClick={() => onOpen({ drawer: "restore" })}>
            {t("restore.action")}
          </Button>
        </GateTip>
      ) : null}
      {backupsOn(database) ? (
        <>
          <BackUpNow project={project} database={database} />
          <CheckSettings project={project} database={database} onClick={settings} />
        </>
      ) : start.known ? (
        <StartButtons
          project={project}
          database={database}
          target={start.target}
          onSettings={settings}
        />
      ) : null}
    </div>
  )
}

/** While backups fail, the way to what can be wrong: the location and its keys. */
function CheckSettings({
  project,
  database,
  onClick,
}: {
  project: string
  database: Database
  onClick: () => void
}) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  if (database.backups.standing.state !== "failing" || !changeable(database)) return null
  return (
    <GateTip gate={gate}>
      <Button onClick={onClick}>{t("dbBackups.check")}</Button>
    </GateTip>
  )
}

/** Backups are known to be off, so starting them overwrites none that could not be read. */
export const startable = (database: Database) =>
  !backupFieldsUnknown(database) &&
  !["unknown", "notInstalled"].includes(database.backups.standing.state)

/** Zeabur set these backups up, and could read them, so its form can change them. */
const changeable = (database: Database) => ownBackups(database) && !backupFieldsUnknown(database)

/** Starts backups with the settings the card shows; without a place for them, asks for one. */
function StartButtons({
  project,
  database,
  target,
  onSettings,
}: {
  project: string
  database: Database
  target: BackupTarget
  onSettings: () => void
}) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const planner = useDraftPlanner(project)
  const start = useStartBackups(project, database, target)
  if (!startable(database)) return null
  if (target.destination === undefined || ownBackups(database))
    return (
      <GateTip gate={gate}>
        <Button onClick={onSettings}>{t("db.backup.setUp")}</Button>
      </GateTip>
    )
  const plan = () => {
    const { request, plan } = start()
    planner.ask(request, plan)
  }
  return (
    <>
      <GateTip gate={gate}>
        <Button variant="secondary" onClick={onSettings}>
          {t("dbBackups.adjust")}
        </Button>
      </GateTip>
      <GateTip gate={gate}>
        <Button onClick={plan}>{t("dbBackups.start")}</Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}

/** Taking a backup of a database now; nothing where that can't work. */
export function useBackUpNow(project: string, database: Database) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "backUpDatabases")
  // A base backup needs the log that is not archived, so it would fail too.
  if (!database.backupAbilities?.onDemand || database.backups.archiveFailure)
    return { act: undefined, dialog: null }
  const act: Act = {
    label: t("db.backup.now"),
    itemIcon: ArchiveIcon,
    gate,
    blocked: database.backups.ready ? undefined : t("db.backup.starting"),
    run: () =>
      planner.ask(zeabur.planDatabaseBackupNow(project, database.engine, database.name), {
        title: t("db.backup.planNow", database.name),
        summary: backUpNowSummary(t, database),
      }),
  }
  return { act, dialog: planner.dialog }
}

export function BackUpNow({
  project,
  database,
  size,
  name,
}: {
  project: string
  database: Database
  size?: "sm"
  /** The database, where the button is one of a list. */
  name?: string
}) {
  const { act, dialog } = useBackUpNow(project, database)
  if (!act) return null
  return (
    <>
      <ActButton act={act} variant="secondary" size={size} name={name} />
      {dialog}
    </>
  )
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex gap-4 px-5 py-3">
      <dt className="w-16 shrink-0 type-body text-secondary">{label}</dt>
      <dd className="flex min-w-0 flex-1 flex-col gap-0.5 type-body text-main">{children}</dd>
    </div>
  )
}

/** A schedule in the time the page shows, its UTC time on hover. */
function ScheduleWords({ cron }: { cron: string }) {
  const t = useT()
  const utc = timeZoneChoice.useValue() === "utc"
  const time = backupTimeOf(cron)
  if (!time) return <Schedule cron={cron} />
  return <span title={timeWords(t, time)}>{localWords(t, time, utc ? 0 : browserOffset())}</span>
}

/** How long backups are kept, as each operator counts it. */
function useRetention(database: Database) {
  const t = useT()
  const retention = database.backups.store?.retention
  if (!retention) return keepsEverything(database) ? t("dbBackups.keepsAll") : undefined
  if (database.backupAbilities?.keeps === "count") return t("dbBackups.keepsCount", retention)
  return t("dbBackups.keepsDays", daysOf(retention) ?? retention)
}

function CurrentFacts(props: { project: string; database: Database }) {
  const t = useT()
  return (
    <>
      <Fact label={t("db.backup.schedule")}>
        <Schedules {...props} />
      </Fact>
      <Fact label={t("dbBackups.place")}>
        <Place {...props} />
      </Fact>
      <Fact label={t("dbBackups.content")}>
        {t(props.database.backupAbilities?.anyTime ? "dbBackups.allAndLog" : "dbBackups.all")}
      </Fact>
    </>
  )
}

function Schedules({ database }: { database: Database }) {
  const t = useT()
  const retention = useRetention(database)
  const { schedules, standing } = database.backups
  if (schedules.length === 0) return <span>{t("db.backup.unscheduled")}</span>
  return schedules.map((s) => {
    const name = s.name.split("/").at(-1)
    return (
      <span key={s.name} className="flex flex-wrap items-center gap-x-2">
        {name === standing.missedSchedule ? <WarnDot /> : null}
        {schedules.length > 1 ? <span className="wrap-anywhere">{name}</span> : null}
        <span>
          <ScheduleWords cron={s.cron} />
          {s.paused ? `${t("common.sep")}${t("backups.paused")}` : null}
          {retention ? `${t("common.sep")}${retention}` : null}
        </span>
      </span>
    )
  })
}

const WarnDot = () => <span aria-hidden="true" className="size-2 shrink-0 rounded-full bg-warn" />

const placeName = (store: Database["backups"]["store"]) => store?.destination ?? store?.name

function Place({ project, database }: { project: string; database: Database }) {
  const { from, known } = useKeysFrom(project, database)
  const { store, standing } = database.backups
  const broken = standing.state === "failing" && !standing.missedSchedule
  return (
    <span className="flex min-w-0 items-center gap-2">
      {broken ? <WarnDot /> : null}
      <span
        className="min-w-0 wrap-anywhere"
        translate="no"
        title={store?.destination ?? undefined}
      >
        {known ? (from ?? placeName(store)) : "\u00a0"}
      </span>
    </span>
  )
}

/** The settings backups start with. */
function StartFacts({ database, start }: { database: Database; start: FirstTarget }) {
  const t = useT()
  const { target, known } = start
  const utc = timeZoneChoice.useValue() === "utc"
  const keeps = keepsEverything(database)
    ? t("dbBackups.keepsAll")
    : t("dbBackups.keepsDays", target.keepDays)
  return (
    <>
      <Fact label={t("db.backup.schedule")}>
        <span>
          {localWords(t, target.time, utc ? 0 : browserOffset())}
          {t("common.sep")}
          {keeps}
        </span>
      </Fact>
      <Fact label={t("dbBackups.place")}>
        {target.destination === undefined ? (
          <span className="text-secondary">{known ? t("dbBackups.noPlace") : "\u00a0"}</span>
        ) : (
          <span translate="no">{target.destination}</span>
        )}
      </Fact>
    </>
  )
}

function Runs(props: TabProps) {
  const t = useT()
  const { database, onOpen } = props
  const settings = backupsOn(database) && changeable(database)
  if (database.backups.runs.length === 0 && !settings) return null
  return (
    <Container
      title={t("dbBackups.records")}
      aria-label={t("dbBackups.records")}
      variant="list"
      titleAction={
        settings ? (
          <More onClick={() => onOpen({ drawer: "settings" })}>{t("backups.settings")}</More>
        ) : undefined
      }
    >
      <RunList {...props} />
    </Container>
  )
}

function RunList(props: TabProps) {
  const t = useT()
  const [all, setAll] = useState(false)
  const { runs, archiveFailure } = props.database.backups
  return (
    <>
      <ul className="flex flex-col divide-y divide-main">
        {archiveFailure ? <ArchiveFailure failure={archiveFailure} /> : null}
        {runs.length === 0 ? (
          <li>
            <EmptyLine>{t("backups.noRun")}</EmptyLine>
          </li>
        ) : null}
        {(all ? runs : runs.slice(0, SHOWN)).map((run) => (
          <RunRow key={run.name} {...props} run={run} />
        ))}
      </ul>
      {all || runs.length <= SHOWN ? null : (
        <button
          type="button"
          className="flex w-full items-center justify-center gap-1 border-t border-main px-4 py-2.5 type-meta font-medium text-secondary transition-colors hover:bg-v2-surface-hover hover:text-main"
          onClick={() => setAll(true)}
        >
          {t("dbBackups.showAll", runs.length)}
          <CaretRightIcon aria-hidden="true" className="size-3.5 rotate-90" />
        </button>
      )}
    </>
  )
}

/** The operator's own words for a failure. */
function Said({ message }: { message?: string | null }) {
  return message ? (
    <span className="block type-mono" translate="no" lang="en">
      {message}
    </span>
  ) : null
}

/** Why the write-ahead log does not reach the backup destination. */
function ArchiveFailure({
  failure,
}: {
  failure: NonNullable<Database["backups"]["archiveFailure"]>
}) {
  const { t, locale } = useI18n()
  return (
    <ListRow
      tone="fail"
      title={
        failure.since
          ? t("dbBackups.logFailedSince", formatDayTime(failure.since, locale))
          : t("dbBackups.logFailed")
      }
      sub={
        <>
          {t("db.backup.archiveHint")}
          <Said message={failure.message} />
        </>
      }
    />
  )
}

const TONE = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
} as const satisfies Record<Schemas.BackupOutcome, string>

function RunRow({ project, database, onOpen, run }: TabProps & { run: Schemas.BackupRun }) {
  const { t, locale } = useI18n()
  const gate = useGate(project, "changeDatabases")
  const stalled = isStalled(database, run)
  const restorable = restorePoints(database).some((p) => p.backup === run.name)
  const at = run.startedAt ?? run.finishedAt
  const title = at ? capitalized(formatDayTime(at, locale)) : run.name
  return (
    <ListRow
      tone={stalled ? "warn" : TONE[run.outcome]}
      title={title}
      sub={<RunNote database={database} run={run} stalled={stalled} />}
    >
      {stalled ? <RemoveBackup project={project} database={database} run={run} /> : null}
      {restorable ? (
        <GateTip gate={gate}>
          <Button
            variant="ghost"
            size="sm"
            aria-label={t("dbBackups.restoreFrom", title)}
            onClick={() => onOpen({ drawer: "restore", backup: run.name })}
          >
            {t("restore.action")}
          </Button>
        </GateTip>
      ) : null}
    </ListRow>
  )
}

interface RunNoteProps {
  database: Database
  run: Schemas.BackupRun
  stalled: boolean
}

function RunNote({ database, run, stalled }: RunNoteProps) {
  const t = useT()
  if (run.error)
    return isRefused(run.error) ? (
      t("dbBackups.runUnread")
    ) : (
      <>
        {t("dbBackups.runUnread")}
        <Said message={run.error.message} />
      </>
    )
  if (stalled) return t("db.backup.stalledNote")
  if (run.locationUnknown)
    return t(
      database.engine === "postgresql" ? "dbBackups.placeUntilNext" : "dbBackups.placeUnknown",
    )
  if (run.outcome === "succeeded") {
    const place = earlierPlace(database, run)
    return place ? (
      <>
        {t(run.restoreFrom ? "dbBackups.earlier" : "dbBackups.elsewhere")}
        <Said message={place} />
      </>
    ) : null
  }
  return (
    <>
      {t(`dbBackups.outcome.${run.outcome}`)}
      <Said message={run.message} />
    </>
  )
}

function RemoveBackup({
  project,
  database,
  run,
}: {
  project: string
  database: Database
  run: Schemas.BackupRun
}) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "backUpDatabases")
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="secondary"
          size="sm"
          onClick={() =>
            planner.ask(
              zeabur.planRemoveDatabaseBackup(project, database.engine, database.name, run.name),
              { title: t("db.backup.removeTitle", run.name), summary: removeBackupSummary(t, run) },
            )
          }
        >
          {t("db.backup.remove")}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}
