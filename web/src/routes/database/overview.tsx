// A database's Overview: its numbers, how to reach it, its last backup, and what happened lately.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries/projects"
import * as zeabur from "@/api/zeabur"
import { Activity, useStops, type Happened } from "@/components/activity"
import { Ago, More } from "@/components/bits"
import { DiagnosisDrawer, diagnosisKey } from "@/components/diagnoses"
import { GateTip, useGate } from "@/components/gate"
import {
  FactValue,
  LineButton,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
} from "@/components/overview-card"
import { useDraftPlanner } from "@/components/plan/planner"
import { ReplicaCount } from "@/components/pods"
import { Problem } from "@/components/problem"
import { Unusable } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { RevealValue, useReveal } from "@/components/reveal"
import { Warnings } from "@/components/store-detail"
import { useStorage } from "@/components/storage-class"
import { useI18n, useT } from "@/i18n"
import { parseQuantity } from "@/lib/amount"
import { formatAgo, formatDayTime } from "@/lib/format"
import { backupStanding, backupTrouble } from "@/model/backup-standing"
import { outcomeHealth } from "@/model/backup-state"
import { workloadsOf } from "@/model/database-parts"
import { amountsOf, storageFixed } from "@/model/database-settings"
import { asksForBackups, backsUp, backupsOn, lastRun } from "@/model/database-backups"
import { withoutPassword } from "@/model/database-access"
import { type Database } from "@/model/databases"
import type { Event, Service } from "@/model/service"
import { canGrow } from "@/model/storage"
import type { DatabaseTab } from "@/lib/page-places"
import { Restored } from "@/components/database-backup/restore"
import { ProblemNotice } from "@/components/problem-notice"
import { NoticeRow } from "@/components/numbers/numbers"
import { DiskNotice, StoreNumbers } from "@/components/store/numbers"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

interface Shown {
  project: string
  database: Database
  onTab: (tab: DatabaseTab) => void
}

export function DatabaseOverview({
  all,
  events,
  onLogs,
  onEvents,
  ...shown
}: Shown & {
  all: Database[]
  events: Event[]
  onLogs: (pod: string) => void
  onEvents: () => void
}) {
  const { project, database } = shown
  const whole = useQuery(projectQuery(project)).data
  const troubled = whole
    ? workloadsOf(database, whole).find((s) => (s.diagnoses?.length ?? 0) > 0)
    : undefined
  return (
    <div className="@container">
      <div className="flex flex-col gap-4 @3xl:gap-5">
        <Restored all={all} project={project} database={database} />
        <StoreNumbers
          project={project}
          store={database}
          desired={database.members}
          limits={limitsOf(database)}
          leader={database.primary ?? database.pods[0]?.name}
        >
          <Notices {...shown} troubled={troubled} />
        </StoreNumbers>
        <OverviewCard>
          <OverviewFacts>
            <Password {...shown} />
            <LastBackup {...shown} />
            <Replicas {...shown} onLogs={onLogs} />
          </OverviewFacts>
        </OverviewCard>
        <Unusable errors={[...(database.errors ?? []), ...(database.backups.errors ?? [])]} />
        <RseqNote project={project} database={database} />
        <Recent {...shown} />
        <Warnings events={events} onEvents={onEvents} />
      </div>
    </div>
  )
}

/** Why it stands as the bar says, and what else is wrong. */
function Notices({
  troubled,
  project,
  database,
  onTab,
}: Shown & {
  /** The workload under the database with something wrong. */
  troubled?: Service
}) {
  const [opened, setOpened] = useState<Schemas.Diagnosis>()
  const storage = useStorage(project)
  const { cause, beside } = problemsOf(database, troubled)
  const said = saidOf(database)
  return (
    <>
      {cause ? (
        <ProblemNotice d={cause} onOpen={setOpened} />
      ) : said ? (
        <NoticeRow dot={<StatusDot health={database.status.health} />}>{said}</NoticeRow>
      ) : null}
      {beside.map((d) => (
        <ProblemNotice key={diagnosisKey(d)} d={d} onOpen={setOpened} />
      ))}
      <DiskNotice
        project={project}
        store={database}
        grows={!storageFixed(database.engine) && canGrow(storage, database.storageClass) !== false}
        onOpen={() => onTab("settings")}
      />
      <BackupNotice project={project} database={database} onTab={onTab} />
      {opened && troubled ? (
        <DiagnosisDrawer
          d={opened}
          service={troubled}
          project={project}
          also={<OperatorSays database={database} />}
          onClose={() => setOpened(undefined)}
        />
      ) : null}
    </>
  )
}

/** What explains a state that is not fine, and what is wrong beside it. */
function problemsOf({ status }: Database, troubled?: Service) {
  const problems = troubled?.diagnoses ?? []
  return status.word === "ready"
    ? { cause: undefined, beside: problems }
    : { cause: problems[0], beside: problems.slice(1) }
}

/** What its operator says of a database that is not ready. */
const saidOf = ({ status, message }: Database) => (status.word === "ready" ? undefined : message)

function OperatorSays({ database }: { database: Database }) {
  const t = useT()
  const said = saidOf(database)
  if (!said) return null
  return (
    <p className="wrap-anywhere">
      {t("db.fact.operator")}
      {t("common.colon")}
      {said}
    </p>
  )
}

function BackupNotice({ database, onTab }: Shown) {
  const { t, locale } = useI18n()
  const trouble = backupTrouble(database)
  if (!trouble) return null
  const words = { unfinished: "db.backup.unfinished", failed: "db.backup.failedAgo" } as const
  const day = (iso: string) => formatDayTime(iso, locale)
  return (
    <NoticeRow
      dot={<StatusDot health="warn" />}
      action={<More onClick={() => onTab("backups")}>{t("db.seeBackups")}</More>}
    >
      {trouble.as === "standing"
        ? backupStanding(t, database, day).outlook
        : trouble.as === "archive"
          ? trouble.since
            ? t("dbBackups.logFailedSince", day(trouble.since))
            : t("dbBackups.logFailed")
          : t(words[trouble.as], formatAgo(trouble.at, locale))}
    </NoticeRow>
  )
}

function Password({ project, database, onTab }: Shown) {
  const t = useT()
  const c = database.connection
  const revealed = useReveal(project, c.secretName)
  const { secret } = revealed
  if (withoutPassword(database))
    return (
      <OverviewFact label={t("db.password")}>
        <LineButton onClick={() => onTab("connection")}>
          <StatusDot health="warn" />
          {t("db.noPassword")}
        </LineButton>
      </OverviewFact>
    )
  if (!c.secretName) return null
  return (
    <OverviewFact label={t("db.password")}>
      <FactValue>
        <RevealValue value={secret?.values?.[c.passwordKey]?.value} reveal={revealed} />
      </FactValue>
      {secret?.problem ? <Problem problem={secret.problem} what={c.secretName} /> : null}
    </OverviewFact>
  )
}

/** The last backup, unless the notice above the numbers tells of it. */
function LastBackup({ database, onTab }: Shown) {
  const t = useT()
  const run = lastRun(database)
  if (!backsUp(database.engine) || backupTrouble(database)) return null
  const none = t(backupsOn(database) ? "db.backup.noRun" : "db.backup.none")
  return (
    <OverviewFact label={t("db.tab.backups")}>
      <LineButton onClick={() => onTab("backups")}>
        {run ? (
          <>
            <StatusDot health={outcomeHealth[run.outcome]} />
            {t(`db.backup.ended.${run.outcome}`)}
            <Ago iso={run.finishedAt ?? run.startedAt} className="text-secondary" />
          </>
        ) : (
          <>
            <StatusDot health={database.backups.standing.health} />
            {none}
          </>
        )}
      </LineButton>
    </OverviewFact>
  )
}

/** How many replicas run, each of them, and what one alone means. */
function Replicas({ project, database, onTab, onLogs }: Shown & { onLogs: (pod: string) => void }) {
  const t = useT()
  return (
    <OverviewFact label={t("pod.pods")}>
      <ReplicaCount
        project={project}
        health={database.ready === database.members ? "ok" : database.status.health}
        pods={database.pods}
        ready={database.ready}
        desired={database.members}
        primary={database.primary}
        onLogs={onLogs}
      >
        <div className="flex flex-col gap-2">
          {database.members === 1 ? (
            <p className="max-w-xs type-meta text-secondary">
              {t("db.noRedundancy", !asksForBackups(database))}
            </p>
          ) : null}
          <More onClick={() => onTab("settings")}>{t("overview.replicaSettings")}</More>
        </div>
      </ReplicaCount>
    </OverviewFact>
  )
}

function limitsOf(database: Database) {
  const { cpuLimit, memoryLimit } = amountsOf(database)
  return { cpu: parseQuantity(cpuLimit, -3), memory: parseQuantity(memoryLimit) }
}

const activityOf = {
  succeeded: "done",
  partiallyFailed: "warn",
  failed: "fail",
  running: "done",
  unknown: "warn",
} as const

/** Its backups and the restarts of its replicas. */
function Recent({ project, database, onTab }: Shown) {
  const t = useT()
  const stops = useStops(project, { kind: database.kind, name: database.name }, database.pods, {
    failing: database.status.health === "fail",
    linked: false,
  })
  const backups = database.backups.runs
    // The one that runs now is the last backup above.
    .filter((run) => !run.error && run.outcome !== "running")
    .map((run): Happened => ({
      id: run.name,
      at: run.finishedAt ?? run.startedAt ?? undefined,
      title: t(`db.backup.ended.${run.outcome}`),
      kind: activityOf[run.outcome],
    }))
  return (
    <Activity
      items={[...stops, ...backups]}
      failed={database.backups.standing.errors?.length ? t("db.backupsFailed") : undefined}
      action={
        backsUp(database.engine) ? (
          <More onClick={() => onTab("backups")}>{t("db.seeBackups")}</More>
        ) : undefined
      }
    />
  )
}

/** MongoDB 8, which needs per-thread caches to start on some kernels. */
function RseqNote({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const planner = useDraftPlanner(project)
  const caches = database.perThreadCaches
  if (!caches) return null
  if (caches === "set")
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
