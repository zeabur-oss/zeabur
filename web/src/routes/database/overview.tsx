// A database's Overview: how it stands, how to reach it, its last backup, and its recent history.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { projectQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { Ago, CopyButton, More } from "@/components/bits"
import { OutsideAddressFact } from "@/routes/store/internet-access"
import { DiagnosisDrawer, diagnosisKey, NextFix } from "@/components/diagnoses"
import { GateTip, useGate } from "@/components/gate"
import {
  FactValue,
  LineButton,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
  OverviewState,
} from "@/components/overview-card"
import { useDraftPlanner } from "@/components/plan/planner"
import { ReplicaCount } from "@/components/pods"
import { Problem } from "@/components/problem"
import { Unusable } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { Mono, RevealValue, useReveal } from "@/components/reveal"
import { Warnings } from "@/components/store-detail"
import { useStorage } from "@/components/storage-class"
import { useDatabaseFill, VolumeFullNote, VolumeUseMissing } from "@/components/volume-use"
import { useSentence, useT } from "@/i18n"
import { parseQuantity } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import { isStalled } from "@/model/backup-standing"
import { outcomeHealth } from "@/model/cluster-backups"
import { workloadsOf } from "@/model/database-parts"
import {
  amountsOf,
  asksForBackups,
  backsUp,
  backupsOn,
  connectionUri,
  dbWord,
  engineName,
  lastRun,
  rseqNote,
  storageFixed,
  type Database,
} from "@/model/databases"
import { statefulSetOf } from "@/model/recent"
import type { Event, Service } from "@/model/service"
import { canGrow } from "@/model/storage"
import type { DatabaseTab } from "@/routes/search"
import { ConnectionDrawer } from "@/routes/database/connection"
import { Restored } from "@/routes/database/restore"
import { RecentHistory, useRecentHistory, type Happened } from "@/routes/service/recent-history"
import { UsageFacts, useStops } from "@/routes/service/service-history"
import { Since } from "@/routes/service/status-card"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

interface Shown {
  project: string
  database: Database
  onTab: (tab: DatabaseTab) => void
}

export function DatabaseOverview({
  events,
  onLogs,
  ...shown
}: Shown & {
  events: Event[]
  onLogs: (pod: string) => void
}) {
  const { project, database, onTab } = shown
  const whole = useQuery(projectQuery(project)).data
  const troubled = whole
    ? workloadsOf(database, whole).find((s) => (s.diagnoses?.length ?? 0) > 0)
    : undefined
  const ready = database.status.word === "ready"
  const recent = useRecentHistory(
    project,
    statefulSetOf(database.primary ?? database.pods[0]?.name),
    database.status.health === "fail",
  )
  const drawn = ["installed", "empty", "loading"].includes(recent.state)
  const [connecting, setConnecting] = useState(false)
  return (
    <div className="@container flex flex-col gap-5">
      <Restored project={project} database={database} />
      <OverviewCard>
        <Standing {...shown} onConnection={() => setConnecting(true)} troubled={troubled} />
        <OverviewFacts>
          <Connection
            project={project}
            database={database}
            linked={!ready && troubled !== undefined}
            opened={connecting}
            onOpen={setConnecting}
          />
          <LastBackup {...shown} />
          <Disk {...shown} />
          <Replicas {...shown} onLogs={onLogs} />
          {drawn ? null : (
            <UsageFacts project={project} pods={database.pods} limits={limitsOf(database)} />
          )}
        </OverviewFacts>
      </OverviewCard>
      <Unusable errors={[...(database.errors ?? []), ...(database.backups.errors ?? [])]} />
      <Cautions project={project} database={database} />
      <Backups {...shown} recent={recent} />
      <Warnings events={events} onEvents={() => onTab("events")} />
    </div>
  )
}

/** The state in words, since when or why, and what to do next. */
function Standing({
  troubled,
  ...shown
}: Shown & {
  /** The workload under the database with something wrong. */
  troubled?: Service
  onConnection: () => void
}) {
  const { project, database } = shown
  const t = useT()
  const [opened, setOpened] = useState<Schemas.Diagnosis>()
  const { status } = database
  const { cause, beside } = problemsOf(database, troubled)
  return (
    <OverviewState
      health={beside.length > 0 ? "warn" : status.health}
      word={t(dbWord(status))}
      since={
        cause ? (
          <Why cause={cause} onMore={() => setOpened(cause)} />
        ) : (
          <SinceLine database={database} />
        )
      }
      actions={<NextStep {...shown} cause={cause} troubled={troubled} />}
    >
      <Beside problems={beside} onOpen={setOpened} />
      {opened && troubled ? (
        <DiagnosisDrawer
          d={opened}
          service={troubled}
          project={project}
          also={<OperatorSays database={database} />}
          onClose={() => setOpened(undefined)}
        />
      ) : null}
    </OverviewState>
  )
}

/** What explains a state that is not fine, or else what is wrong beside one that is. */
function problemsOf({ status }: Database, troubled?: Service) {
  const problems = troubled?.diagnoses ?? []
  return status.word === "ready"
    ? { cause: undefined, beside: problems }
    : { cause: problems[0], beside: [] }
}

function Why({ cause, onMore }: { cause: Schemas.Diagnosis; onMore: () => void }) {
  const t = useT()
  const write = useSentence()
  return (
    <span className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
      <span className="min-w-0 break-words">{write(cause.cause)}</span>
      <More onClick={onMore}>{t("overview.why")}</More>
    </span>
  )
}

/** What its operator says of a database that is not ready. */
const saidOf = ({ status, message }: Database) => (status.word === "ready" ? undefined : message)

function SinceLine({ database }: { database: Database }) {
  const t = useT()
  const said = saidOf(database)
  if (said) return said
  return database.status.health === "progress" ? t("overview.updates") : <Since of={database} />
}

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

/** What is wrong with a database that works. */
function Beside({
  problems,
  onOpen,
}: {
  problems: Schemas.Diagnosis[]
  onOpen: (d: Schemas.Diagnosis) => void
}) {
  const write = useSentence()
  if (problems.length === 0) return null
  return (
    <div className="mt-3 flex flex-col items-start gap-0.5">
      {problems.map((d) => (
        <LineButton key={diagnosisKey(d)} onClick={() => onOpen(d)}>
          <StatusDot health={d.severity} />
          <span className="min-w-0 font-medium break-words">{write(d.cause)}</span>
        </LineButton>
      ))}
    </div>
  )
}

/** Logs, and the step that removes the cause; without one, how to connect. */
function NextStep({
  project,
  cause,
  troubled,
  onTab,
  onConnection,
}: Shown & { cause?: Schemas.Diagnosis; troubled?: Service; onConnection: () => void }) {
  const t = useT()
  const logs = useLogsReadable(project)
  return (
    <>
      {logs ? (
        <Button variant="secondary" onClick={() => onTab("logs")}>
          {t("deployments.seeLogs")}
        </Button>
      ) : null}
      {cause && troubled ? (
        <NextFix d={cause} project={project} service={troubled} />
      ) : (
        <Button variant="secondary" onClick={onConnection}>
          {t("overview.seeConnection")}
        </Button>
      )}
    </>
  )
}

/** What most services need to connect; the rest opens beside the page. */
function Connection({
  project,
  database,
  linked,
  opened,
  onOpen,
}: {
  project: string
  database: Database
  /** Links to the rest here, while the card's buttons are for a fix. */
  linked: boolean
  opened: boolean
  onOpen: (open: boolean) => void
}) {
  const t = useT()
  const c = database.connection
  const address = `${c.host}:${c.port}`
  const revealed = useReveal(project, c.secretName)
  const { secret } = revealed
  const password = secret?.values?.[c.passwordKey]?.value
  const username = c.username ?? secret?.values?.[c.usernameKey ?? ""]?.value
  return (
    <>
      <OverviewFact label={t("trace.step.service")}>
        <FactValue>
          <Mono text={address} />
          <CopyButton value={address} of={address} />
          {linked ? <More onClick={() => onOpen(true)}>{t("overview.connection")}</More> : null}
        </FactValue>
      </OverviewFact>
      <OutsideAddressFact project={project} inside={c} />
      <OverviewFact label={t("db.password")}>
        <FactValue>
          <RevealValue value={password} reveal={revealed} />
        </FactValue>
        {secret?.problem ? <Problem problem={secret.problem} what={c.secretName} /> : null}
      </OverviewFact>
      {opened ? (
        <ConnectionDrawer
          project={project}
          database={database}
          username={username}
          uri={(at) =>
            connectionUri({ ...database, connection: { ...c, username, ...at } }, password)
          }
          onClose={() => onOpen(false)}
        />
      ) : null}
    </>
  )
}

/** Whether the server could read how its backups stand. */
const backupsRead = ({ backups }: Database) => backups.standing.state !== "unknown"

function LastBackup({ database, onTab }: Shown) {
  const t = useT()
  const run = lastRun(database)
  if (!backsUp(database.engine)) return null
  const stalled = run && isStalled(database, run)
  const none = backupsRead(database)
    ? t(backupsOn(database) ? "db.backup.noRun" : "db.backup.none")
    : t("db.backupsFailed")
  return (
    <OverviewFact label={t("db.tab.backups")}>
      <LineButton onClick={() => onTab("backups")}>
        {run ? (
          <>
            <StatusDot health={stalled ? "warn" : outcomeHealth[run.outcome]} />
            {stalled ? t("db.backup.stalled") : t(`db.backup.ended.${run.outcome}`)}
            <Ago iso={run.finishedAt ?? run.startedAt} className="text-secondary" />
          </>
        ) : (
          <>
            <StatusDot health="warn" />
            {none}
          </>
        )}
      </LineButton>
    </OverviewFact>
  )
}

/** How full its disk is, since a full one stops the database; else its size, and why no more is
 * known. */
function Disk({ project, database, onTab }: Shown) {
  const t = useT()
  const { memory, amount } = useQuantityFormat()
  const storage = useStorage(project)
  const { fill, missing } = useDatabaseFill(project, database.claims)
  if (!fill)
    return database.storage ? (
      <OverviewFact label={t("db.fact.storage")}>
        <FactValue>{amount(database.storage, "bytes")}</FactValue>
        <VolumeUseMissing reason={missing} />
      </OverviewFact>
    ) : null
  const used = t("cluster.usedOf", memory(fill.takenBytes), memory(fill.capacityBytes))
  return (
    <OverviewFact label={t("db.fact.storage")}>
      <LineButton onClick={() => onTab("settings")}>
        <StatusDot health={fill.health} />
        <span className="tabular-nums">
          {fill.replicas > 1 ? t("volume.fullestOf", used, fill.replicas) : used}
        </span>
      </LineButton>
      <VolumeFullNote
        fill={fill}
        grows={!storageFixed(database.engine) && canGrow(storage, database.storageClass)}
      />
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

/** Its recent history, with the backups where a service has its deployments. */
function Backups({
  project,
  database,
  recent,
  onTab,
}: Shown & { recent: ReturnType<typeof useRecentHistory> }) {
  const t = useT()
  const backups = database.backups.runs.filter((run) => !run.error)
  return (
    <RecentHistory
      recent={recent}
      lane={{
        label: t("db.tab.backups"),
        items: backups.map((run): Happened => ({
          id: run.name,
          at: run.finishedAt ?? run.startedAt ?? undefined,
          title: t(`backups.${run.outcome}`),
          tone: outcomeHealth[run.outcome],
          onOpen: () => onTab("backups"),
        })),
        empty: (range) => t("db.noBackupsIn", range),
        none:
          backups.length > 0
            ? undefined
            : t(backupsOn(database) ? "db.backup.noRun" : "db.backup.none"),
        failed: backupsRead(database) ? undefined : t("db.backupsFailed"),
      }}
      stops={useStops(project, { kind: database.kind, name: database.name }, database.pods, false)}
      limits={limitsOf(database)}
      created={database.createdAt}
    />
  )
}

/** What the person who runs this database should know of its engine. */
function Cautions({ project, database }: { project: string; database: Database }) {
  const t = useT()
  return (
    <>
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
