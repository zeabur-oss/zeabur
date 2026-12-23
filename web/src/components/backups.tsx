import { Link } from "@tanstack/react-router"
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { backupsQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { objectPlace } from "@/lib/objects"
import { cn } from "@/lib/utils"
import { finishedOf, stateBadge } from "@/model/backup-state"
import type { Health } from "@/model/service"
import { isRefused, subjectOf } from "@/lib/status"

type Outcome = Schemas.BackupOutcome
export type Coverage = Schemas.BackupCoverage

const outcomeHealth: Record<Outcome, Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
}

const row = "flex items-center gap-2.5 border-t border-rule py-2.5"

/** A backup object's name, linked to the object on the Objects page when the server names it. */
export function ObjectName({
  link,
  children,
}: {
  link?: Schemas.ObjectReference | null
  children: ReactNode
}) {
  const place = link ? objectPlace(link) : undefined
  if (!place) return children
  const { project, object } = place
  return (
    <Link
      to="/projects/$project/objects"
      params={{ project }}
      search={{ object }}
      className="hover:underline"
    >
      {children}
    </Link>
  )
}

export function useBackups(project: string) {
  return useQuery(backupsQuery(project))
}

/** The backup tools that schedule a target, such as k8up and velero. */
export const toolsOf = (coverage: Coverage) => [
  ...new Set(coverage.scheduledBy.map((s) => s.split(":")[0] ?? s)),
]

/** A target's newest backup that reads. */
export const lastOf = (coverage: Coverage) => coverage.points.find((r) => !r.error)

/** A target's newest finished backup that reads: the one its state rests on. */

/** A namespace row with nothing backing it up would only repeat the provider note. */
export function shownCoverage(coverage: Coverage[]) {
  return coverage.filter(
    (c) => c.target.kind !== "namespace" || c.scheduledBy.length > 0 || c.points.length > 0,
  )
}

/** The targets whose newest finished backup failed, for Needs attention. */
export const failingCoverage = (coverage: Coverage[]) =>
  coverage.filter((c) => c.state === "failing")

/** A target's state as the server worked it out, with when its last finished backup ended. */
export function CoverageState({ coverage }: { coverage: Coverage }) {
  const t = useT()
  const badge = stateBadge(t, coverage)
  if (!badge.pill)
    return <span className="shrink-0 type-meta text-muted-foreground">{badge.label}</span>
  const finished = finishedOf(coverage)
  return (
    <span className="flex shrink-0 items-center gap-2">
      <StatusPill health={badge.health} size="sm" dot={badge.dot}>
        {badge.label}
      </StatusPill>
      {finished ? (
        <Ago
          iso={finished.finishedAt ?? finished.startedAt}
          className="type-meta text-muted-foreground"
        />
      ) : null}
    </span>
  )
}

/** What is backed up and by which tools, or what could not be read. */
export function CoverageName({ coverage }: { coverage: Coverage }) {
  const t = useT()
  const { target, errors } = coverage
  return [
    target.kind === "namespace" ? t("backups.namespace") : target.name,
    errors.length > 0
      ? t("backups.unreadable", errors.map(subjectOf).join(", "))
      : toolsOf(coverage).join(", ") || t("backups.unscheduled"),
  ].join(t("common.sep"))
}

/** A target's backups; `detail` replaces the providers line, `action` follows the status. */
export function CoverageRow({
  coverage,
  detail,
  action,
}: {
  coverage: Coverage
  detail?: ReactNode
  action?: ReactNode
}) {
  const t = useT()
  const providers = toolsOf(coverage)
  const unreadable = coverage.errors.length > 0
  return (
    <li className={cn(row, "flex-wrap")}>
      <div className={cn("flex min-w-0 flex-1 flex-col", action && "min-w-48")}>
        <span className="truncate type-mono" translate="no">
          {coverage.target.kind === "namespace" ? t("backups.namespace") : coverage.target.name}
        </span>
        <span
          className={cn("type-meta text-muted-foreground", !detail && !unreadable && "truncate")}
        >
          {unreadable
            ? t("backups.unreadable", coverage.errors.map(subjectOf).join(", "))
            : (detail ?? (providers.length > 0 ? providers.join(", ") : t("backups.unscheduled")))}
        </span>
      </div>
      <CoverageState coverage={coverage} />
      {action}
    </li>
  )
}

/** How many of a target's own backups its card lists. */
export const POINTS_SHOWN = 5

/**
 * A target's own backups, newest first: when, how it went, and the provider's message. A backup
 * that `stalled` says so, and `action` follows its status.
 */
export function PointList({
  points,
  stalled,
  action,
}: {
  points: Schemas.BackupRun[]
  stalled?: (run: Schemas.BackupRun) => boolean
  action?: (run: Schemas.BackupRun) => ReactNode
}) {
  if (points.length === 0) return null
  return (
    <ul className="flex flex-col pl-3">
      {points.map((r) => (
        <PointRow
          key={`${r.provider}:${r.name}`}
          run={r}
          stalled={stalled?.(r) ?? false}
          action={action?.(r)}
        />
      ))}
    </ul>
  )
}

function PointRow({
  run,
  stalled,
  action,
}: {
  run: Schemas.BackupRun
  stalled: boolean
  action?: ReactNode
}) {
  return (
    <li className={cn(row, stalled && "flex-wrap")}>
      <span className="shrink-0 type-meta">
        <ObjectName link={run.object}>
          <Ago iso={run.finishedAt ?? run.startedAt} />
        </ObjectName>
      </span>
      <PointNote run={run} stalled={stalled} />
      <PointOutcome run={run} stalled={stalled} />
      {action}
    </li>
  )
}

/** What the provider says of a backup, or why it cannot be read; a stalled one says so. */
function PointNote({ run, stalled }: { run: Schemas.BackupRun; stalled: boolean }) {
  const t = useT()
  const note = stalled ? t("db.backup.stalledNote") : (run.error?.message ?? run.message ?? "")
  return (
    <span
      className={cn(
        "min-w-0 flex-1 type-meta text-muted-foreground",
        stalled ? "min-w-40" : "truncate",
      )}
      title={note}
    >
      {note}
    </span>
  )
}

function PointOutcome({ run, stalled }: { run: Schemas.BackupRun; stalled: boolean }) {
  const t = useT()
  return (
    <StatusPill health={stalled ? "warn" : outcomeHealth[run.outcome]} size="sm">
      {stalled ? t("db.backup.stalled") : t(`backups.${run.outcome}`)}
    </StatusPill>
  )
}

export function ProviderNotes({ data }: { data: Schemas.ProjectBackups }) {
  const t = useT()
  const installed = data.providers.filter((p) => !p.error)
  const refused = data.providers.filter((p) => isRefused(p.error))
  return (
    <>
      {installed.length === 0 && refused.length === 0 ? (
        <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
          {t("backups.noProvider")}
          {t("common.gap")}
          <Link to="/cluster/components" className="text-foreground hover:underline">
            {t("backups.seeComponents")}
          </Link>
        </p>
      ) : null}
      {refused.map((p) => (
        <p key={p.module} className="border-t border-rule py-2.5 type-meta text-muted-foreground">
          {t("backups.refused", p.module)}
        </p>
      ))}
    </>
  )
}
