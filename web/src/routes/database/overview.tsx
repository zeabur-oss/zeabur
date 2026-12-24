// A database's Overview: how it stands, how to reach it, its last backup, and its recent history.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import FileTextIcon from "~icons/ph/file-text"
import WarningIcon from "~icons/ph/warning"

import { useLogsReadable } from "@/api/logs-access"
import { projectQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { Ago, CopyButton, More } from "@/components/bits"
import { ConnectServices } from "@/components/connect"
import { Diagnoses, DiagnosisBody } from "@/components/diagnoses"
import { GateTip, useGate } from "@/components/gate"
import { useDraftPlanner } from "@/components/plan/planner"
import { ReplicaCount } from "@/components/pods"
import { Problem } from "@/components/problem"
import { Unusable } from "@/components/refused"
import { Fact, Facts, Sheet } from "@/components/section"
import { StatusPill } from "@/components/status"
import { Mono, Revealed, useReveal, Warnings } from "@/components/store-detail"
import { useSentence, useT } from "@/i18n"
import { parseQuantity } from "@/lib/amount"
import { useNow } from "@/lib/page-visible"
import { claimObjectLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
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
  isStalled,
  lastRun,
  rseqNote,
  type Database,
} from "@/model/databases"
import { statefulSetOf } from "@/model/recent"
import type { Event, Service } from "@/model/service"
import type { DatabaseTab } from "@/routes/search"
import { Outside } from "@/routes/database/outside"
import { Restored } from "@/routes/database/restore"
import { RecentHistory, useRecentHistory, type Happened } from "@/routes/service/recent-history"
import { UsageFacts, useStops } from "@/routes/service/service-history"
import { Since } from "@/routes/service/status-card"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"

interface Shown {
  project: string
  database: Database
  onTab: (tab: DatabaseTab) => void
}

export function DatabaseOverview({
  events,
  backupsReadable,
  onLogs,
  ...shown
}: Shown & {
  events: Event[]
  backupsReadable: boolean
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
  return (
    <div className="flex flex-col gap-8">
      <Restored project={project} database={database} />
      <Sheet>
        <Standing {...shown} troubled={ready ? undefined : troubled} onLogs={onLogs} />
        <Facts>
          <Connection project={project} database={database} />
          <LastBackup {...shown} readable={backupsReadable} />
          {drawn ? null : (
            <UsageFacts project={project} pods={database.pods} limits={limitsOf(database)} />
          )}
          <Built project={project} database={database} />
        </Facts>
      </Sheet>
      <Unusable errors={[...(database.errors ?? []), ...(database.backups.errors ?? [])]} />
      <Cautions project={project} database={database} troubled={ready ? troubled : undefined} />
      <Backups {...shown} recent={recent} readable={backupsReadable} />
      <Warnings events={events} onEvents={() => onTab("events")} />
      <Outside project={project} database={database} />
    </div>
  )
}

/** The state in words, since when, why, and what to do next. */
function Standing({
  project,
  database,
  troubled,
  onTab,
  onLogs,
}: Shown & {
  /** The workload under a database that does not work, with what is wrong. */
  troubled?: Service
  onLogs: (pod: string) => void
}) {
  const t = useT()
  const write = useSentence()
  const logs = useLogsReadable(project)
  const cause = troubled?.diagnoses?.[0]
  const { status } = database
  return (
    <section
      aria-label={t("overview.status")}
      aria-live="polite"
      className="flex flex-col gap-4 px-5 py-5"
    >
      <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
        <div className="flex min-w-0 flex-1 basis-60 flex-col gap-1">
          <h2 className="type-name font-medium text-main">
            <SwapText>{t(dbWord(status))}</SwapText>
          </h2>
          <Since of={database} />
        </div>
        <span className="flex items-center gap-2 type-body text-secondary">
          {t("pod.pods")}
          <ReplicaCount
            project={project}
            pods={database.pods}
            ready={database.ready}
            desired={database.members}
            primary={database.primary}
            onLogs={onLogs}
          >
            <More onClick={() => onTab("settings")}>{t("overview.replicaSettings")}</More>
          </ReplicaCount>
        </span>
        {cause || !logs ? null : (
          <Button variant="outline" size="sm" onClick={() => onTab("logs")}>
            <FileTextIcon aria-hidden="true" data-icon="inline-start" />
            {t("diagnosis.action.logs")}
          </Button>
        )}
      </div>
      {cause && troubled ? (
        <div className="flex flex-col gap-1.5 type-body">
          <p className="text-sm font-medium break-words text-main">{write(cause.cause)}</p>
          <DiagnosisBody d={cause} service={troubled} project={project} lead />
        </div>
      ) : null}
      {database.message && status.word !== "ready" ? (
        <p className="type-body wrap-anywhere">
          <span className="text-secondary">
            {t("db.fact.operator")}
            {t("common.colon")}
          </span>
          {database.message}
        </p>
      ) : null}
    </section>
  )
}

/** What a service needs to connect. */
function Connection({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const c = database.connection
  const revealed = useReveal(project, c.secretName)
  const secret = revealed.secret
  const password = secret?.values?.[c.passwordKey]?.value
  const username = c.username ?? secret?.values?.[c.usernameKey ?? ""]?.value
  const uri = connectionUri({ ...database, connection: { ...c, username } }, password)
  return (
    <>
      <Fact label={t("trace.step.service")}>
        <Mono text={c.host} />
        <CopyButton value={c.host} of={c.host} />
        <span className="shrink-0 text-secondary">{`${t("db.port")} ${c.port}`}</span>
      </Fact>
      <Fact label={t("db.password")}>
        <Revealed value={password} reveal={revealed} />
        {secret?.problem ? <Problem problem={secret.problem} what={c.secretName} /> : null}
      </Fact>
      <Username named={username} inSecret={c.usernameKey ? c.secretName : undefined} />
      <DatabaseName database={database} />
      <Fact label={t("db.uri")}>
        <Mono text={uri} />
        <CopyButton value={uri} of={t("db.uri")} />
      </Fact>
      <Fact label={t("db.connect")}>
        <div className="min-w-0 flex-1">
          <ConnectServices project={project} database={database} />
        </div>
      </Fact>
    </>
  )
}

function Username({ named, inSecret }: { named?: string; inSecret?: string }) {
  const t = useT()
  if (!named && !inSecret) return null
  return (
    <Fact label={t("db.username")}>
      {named ? (
        <Mono text={named} />
      ) : (
        <span className="text-secondary">{t("db.inSecret", inSecret ?? "")}</span>
      )}
    </Fact>
  )
}

function DatabaseName({ database }: { database: Database }) {
  const t = useT()
  const name = database.connection.database
  if (!name && database.engine !== "mysql") return null
  return (
    <Fact label={t("db.database")}>
      {name ? <Mono text={name} /> : <span className="text-secondary">{t("db.noDatabase")}</span>}
    </Fact>
  )
}

function LastBackup({ database, readable, onTab }: Shown & { readable: boolean }) {
  const t = useT()
  const now = useNow(60_000)
  const run = lastRun(database)
  if (!backsUp(database.engine)) return null
  const stalled = run && isStalled(database, run, now)
  return (
    <Fact
      label={t("db.backup.last")}
      action={<More onClick={() => onTab("backups")}>{t("db.tab.backups")}</More>}
    >
      {run ? (
        <>
          <StatusPill health={stalled ? "warn" : outcomeHealth[run.outcome]} size="sm">
            {stalled ? t("db.backup.stalled") : t(`backups.${run.outcome}`)}
          </StatusPill>
          <Ago iso={run.finishedAt ?? run.startedAt} />
        </>
      ) : (
        <span className="text-secondary">
          {t(
            readable
              ? backupsOn(database)
                ? "db.backup.noRun"
                : "db.backup.none"
              : "db.backupsFailed",
          )}
        </span>
      )}
    </Fact>
  )
}

/** Its version, storage and what each replica reserves. */
function Built({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const { cpuRequest, memoryRequest } = amountsOf(database)
  const reserved = [
    cpuRequest && amount(cpuRequest, "cpu"),
    memoryRequest && amount(memoryRequest, "bytes"),
  ].filter(Boolean)
  return (
    <>
      <Fact label={t("db.fact.version")}>
        <span className="truncate" translate="no" title={database.image ?? undefined}>
          {database.version ?? "—"}
        </span>
      </Fact>
      <Fact label={t("db.fact.storage")}>
        <Storage project={project} database={database} />
      </Fact>
      <Fact label={t("db.fact.reserved")}>
        {reserved.length > 0 ? reserved.join(t("common.sep")) : "—"}
      </Fact>
    </>
  )
}

function storageOf(database: Database, amount: (raw: string, dimension: "bytes") => string) {
  if (!database.storage) return "—"
  const each = amount(database.storage, "bytes")
  return database.members > 1 ? `${database.members} × ${each}` : each
}

/** The storage each replica has, linked to its volume, or to the objects of the database when
 * it has several. */
function Storage({ project, database }: { project: string; database: Database }) {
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

function limitsOf(database: Database) {
  const { cpuLimit, memoryLimit } = amountsOf(database)
  return { cpu: parseQuantity(cpuLimit, -3), memory: parseQuantity(memoryLimit) }
}

/** Its recent history, with the backups where a service has its deployments. */
function Backups({
  project,
  database,
  recent,
  readable,
  onTab,
}: Shown & { recent: ReturnType<typeof useRecentHistory>; readable: boolean }) {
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
        failed: readable ? undefined : t("db.backupsFailed"),
      }}
      stops={useStops(project, { kind: database.kind, name: database.name }, database.pods, false)}
      limits={limitsOf(database)}
      created={database.createdAt}
    />
  )
}

/** Warnings about this database and the services under it. */
function Cautions({
  project,
  database,
  troubled,
}: {
  project: string
  database: Database
  troubled?: Service
}) {
  const t = useT()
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
