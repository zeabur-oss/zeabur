// PROTOTYPE (VITE_PROTO_BACKUPS=1): one card per backup target, conclusion first (zeabur#1297).
import { Link } from "@tanstack/react-router"
import { Fragment, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { Ago } from "@/components/bits"
import { Schedule } from "@/components/schedule"
import { StatusPill } from "@/components/status"
import { useI18n } from "@/i18n"
import { objectPlace } from "@/lib/objects"
import { useQuery } from "@tanstack/react-query"
import { projectQuery } from "@/api/queries"
import { ownerChain, ownerName } from "@/model/owners"
import { formatTime } from "@/lib/format"
import type { Schemas } from "@/api/client"
import { useBackups } from "@/components/backups"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import type { BackupProblem } from "@/model/backup-problems.prototype"
import { BackUpNow } from "@/components/volume-backups"
import { VolumeRestore } from "@/components/volume-restore"
import { backupTargets, type BackupTarget, type Point } from "@/model/backup-targets.prototype"
import type { Health, Service } from "@/model/service"

const health: Record<BackupTarget["state"], Health> = {
  ok: "ok",
  failing: "fail",
  running: "progress",
  none: "warn",
}
const stateWord: Record<BackupTarget["state"], string> = {
  ok: "正常",
  failing: "失敗",
  running: "正在備份",
  none: "沒有備份",
}
const outcomeHealth: Record<Point["outcome"], Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
}
const outcomeWord: Record<Point["outcome"], string> = {
  succeeded: "成功",
  partiallyFailed: "部分失敗",
  failed: "失敗",
  running: "進行中",
  unknown: "不明",
}
const provider: Record<string, string> = {
  k8up: "K8up",
  velero: "Velero",
  "mariadb-operator": "MariaDB Operator",
  "cloudnative-pg": "CloudNativePG",
}

/** A failure message in words; the Job and K8up messages that only say "it failed" say so. */
function reason(message?: string | null) {
  if (!message) return undefined
  if (/backoff limit|has 0 succeeded, \d+ failed/.test(message))
    return "重試次數用完了。執行備份的 Pod 已被清掉，沒有留下失敗原因。"
  return message
}

function When({ iso }: { iso?: string | null }) {
  const { locale } = useI18n()
  if (!iso) return null
  return (
    <span title={formatTime(iso, locale)}>
      <Ago iso={iso} />
    </span>
  )
}

function Conclusion({ target }: { target: BackupTarget }) {
  const { newest, lastGood } = target
  if (!newest) return <p>還沒有備份過。</p>
  const what = newest.manual ? "手動備份" : "備份"
  if (target.state === "failing")
    return (
      <p>
        最近一次{what}失敗（
        <When iso={newest.at} />
        ）。
        {lastGood ? (
          <>
            最後一次成功是 <When iso={lastGood.at} />。
          </>
        ) : (
          "還沒有成功過。"
        )}
      </p>
    )
  return (
    <p>
      最近一次{what}
      {target.state === "running" ? "正在進行" : "成功"}（
      <When iso={newest.at} />
      ）。
    </p>
  )
}

const keepWords: Record<string, string> = {
  last: "最新",
  hourly: "每小時",
  daily: "每日",
  weekly: "每週",
  monthly: "每月",
  yearly: "每年",
}

function Keeps({ target }: { target: BackupTarget }) {
  const counts = Object.entries(target.schedule?.retention ?? {}).filter(([, n]) => n > 0)
  if (counts.length > 0)
    return <>保留{counts.map(([k, n]) => `${keepWords[k] ?? k} ${n} 份`).join("、")}</>
  const hours = target.retention?.match(/^(\d+)h$/)?.[1]
  if (hours) return <>保留 {Number(hours) / 24} 天</>
  return target.retention ? <>保留 {target.retention}</> : null
}

/** The Job a run ran as: a Job of the run's name, or one a Backup of that name owns. */
function useJobs(project: string) {
  const view = useQuery({ ...projectQuery(project), select: undefined }).data
  return (point: Point) => {
    if (!view) return undefined
    const job = view.services.find(
      (s) =>
        s.kind === "Job" &&
        (s.name === point.name ||
          ownerChain(s, view.owners ?? []).some((o) => ownerName(o) === point.name)),
    )
    if (!job) return undefined
    return objectPlace({
      group: "batch",
      version: "v1",
      resource: "jobs",
      name: job.name,
      namespace: project,
    })
  }
}

function JobLink({
  place,
  children,
}: {
  place: ReturnType<typeof objectPlace>
  children: ReactNode
}) {
  return (
    <Link
      to="/projects/$project/objects"
      params={{ project: place.project }}
      search={{ object: place.object }}
      className="underline decoration-rule underline-offset-2 hover:decoration-current"
    >
      {children}
    </Link>
  )
}

const SHOWN = 6

export function BackupCard({
  project,
  target,
  actions,
  restore,
}: {
  project: string
  target: BackupTarget
  actions?: ReactNode
  restore?: ReactNode
}) {
  const failed = target.state === "failing" ? reason(target.newest?.message) : undefined
  const jobOf = useJobs(project)
  const newestJob = target.newest ? jobOf(target.newest) : undefined
  return (
    <section className="flex flex-col rounded-xl border border-v2-border bg-card">
      <div className="flex flex-col gap-3 px-5 py-4">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
          <h3 className="min-w-0 flex-1 truncate text-sm font-medium" translate="no">
            {target.name}
          </h3>
          <StatusPill health={health[target.state]} size="sm">
            {stateWord[target.state]}
          </StatusPill>
        </div>
        <div className="flex flex-col gap-1 type-body">
          <Conclusion target={target} />
          {failed ? <p className="text-secondary">原因：{failed}</p> : null}
          {target.state === "failing" ? (
            <p className="text-secondary">
              先按「立即備份」再試一次。
              {newestJob ? (
                <>
                  想看原始紀錄，可以開啟這次的 <JobLink place={newestJob}>Job</JobLink>。
                </>
              ) : null}
            </p>
          ) : null}
        </div>
        {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
      </div>
      {target.points.length > 0 ? (
        <div className="border-t border-rule">
          <h4 className="px-5 pt-3 pb-1 type-meta text-secondary">備份點</h4>
          <ul>
            {target.points.slice(0, SHOWN).map((p) => (
              <li
                key={p.name}
                className="flex items-center gap-3 border-t border-rule px-5 py-2.5 type-body first:border-t-0"
              >
                <span className="w-28 shrink-0">
                  <When iso={p.at} />
                </span>
                <span className="min-w-0 flex-1 truncate text-secondary">
                  {p.manual ? "手動" : "排程"}
                </span>
                {p.outcome === "failed" && jobOf(p) ? (
                  <span className="type-meta">
                    <JobLink place={jobOf(p)!}>Job</JobLink>
                  </span>
                ) : null}
                <StatusPill health={outcomeHealth[p.outcome]} size="sm">
                  {outcomeWord[p.outcome]}
                </StatusPill>
              </li>
            ))}
          </ul>
          {target.points.length > SHOWN ? (
            <p className="px-5 pb-3 type-meta text-tertiary">
              還有 {target.points.length - SHOWN} 個較舊的備份點
            </p>
          ) : null}
        </div>
      ) : null}
      {restore ? <div className="border-t border-rule px-5 py-3">{restore}</div> : null}
      <details className="group border-t border-rule">
        <summary className="flex cursor-pointer list-none items-center gap-2 px-5 py-3 type-meta text-secondary hover:text-main">
          <CaretRightIcon
            className="size-3 transition-transform group-open:rotate-90"
            aria-hidden="true"
          />
          排程與存放位置
        </summary>
        <dl className="grid grid-cols-[6rem_1fr] gap-x-3 gap-y-2 px-5 pb-4 type-meta max-sm:grid-cols-1">
          {target.schedule ? (
            <>
              <dt className="text-secondary">排程</dt>
              <dd>
                <Schedule cron={target.schedule.cron} />，
                <Keeps target={target} />
              </dd>
              <dt className="text-secondary">由誰執行</dt>
              <dd>{provider[target.schedule.provider] ?? target.schedule.provider}</dd>
            </>
          ) : null}
          {target.destination ? (
            <>
              <dt className="text-secondary">存放位置</dt>
              <dd className="truncate font-mono" translate="no" title={target.destination}>
                {target.destination.replace(/^s3:/, "")}
              </dd>
            </>
          ) : null}
          {target.coveredBy.map((c) => (
            <Fragment key={c.name}>
              <dt className="text-secondary">整個專案</dt>
              <dd>
                {provider[c.provider] ?? c.provider} 也會備份整個專案
                {c.last ? (
                  <>
                    ，最近一次{outcomeWord[c.last.outcome]}（
                    <When iso={c.last.at} />）
                  </>
                ) : null}
              </dd>
            </Fragment>
          ))}
        </dl>
      </details>
    </section>
  )
}

/** Storage tab: one card per backed-up volume of this service. */
export function VolumeBackupCards({
  project,
  service,
  claims,
  mounts,
}: {
  project: string
  service: Service
  claims: string[]
  mounts: Record<string, Schemas.Mount>
}) {
  const data = useBackups(project).data
  const targets = backupTargets(data).filter((b) => claims.includes(b.name))
  if (targets.length === 0) return null
  return (
    <section aria-labelledby="storage-backups" className="flex flex-col gap-3">
      <h2 id="storage-backups" className="text-sm font-medium">
        備份
      </h2>
      {targets.map((target) => (
        <BackupCard
          key={target.name}
          project={project}
          target={target}
          actions={
            target.schedule ? (
              <BackUpNow project={project} claim={target.name} schedule={target.schedule} />
            ) : null
          }
          restore={
            <VolumeRestore
              project={project}
              service={service}
              claim={target.name}
              mount={mounts[target.name]}
            />
          }
        />
      ))}
    </section>
  )
}

/** Database Backups tab: the database as one target; Back up now stays in the page header. */
export function DatabaseBackupCard({
  project,
  database,
}: {
  project: string
  database: Schemas.Database
}) {
  const data = useBackups(project).data
  const target = backupTargets(data, [database]).find((b) => b.kind === "database")
  if (!target) return null
  return <BackupCard project={project} target={target} />
}

/** Home and project overview: one row per failing backup target. */
export function BackupProblemRow({
  problem,
  showProject,
}: {
  problem: BackupProblem
  showProject?: boolean
}) {
  const { target } = problem
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-rule px-4 py-3 first:border-t-0">
      <div className="flex min-w-60 flex-1 flex-col gap-1">
        <span className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          <span className="flex min-w-0 items-baseline gap-1.5">
            {showProject ? (
              <>
                <span className="type-meta text-muted-foreground" translate="no">
                  {problem.project}
                </span>
                <span aria-hidden="true" className="type-meta text-muted-foreground">
                  /
                </span>
              </>
            ) : null}
            <span className="truncate font-semibold" translate="no">
              {target.name}
            </span>
            <span className="type-meta text-muted-foreground">
              {target.kind === "database" ? "資料庫備份" : "磁碟備份"}
            </span>
          </span>
          <StatusPill health="fail" size="sm">
            失敗
          </StatusPill>
        </span>
        <span className="type-meta text-secondary">
          <Conclusion target={target} />
        </span>
      </div>
      {problem.link ? (
        <Link {...problem.link} className={buttonVariants({ variant: "outline", size: "sm" })}>
          查看備份
        </Link>
      ) : null}
    </li>
  )
}
