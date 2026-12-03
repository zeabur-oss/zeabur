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
import type { Health } from "@/model/service"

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
  link?: Schemas.ObjectLink | null
  children: ReactNode
}) {
  if (!link) return children
  const { project, object } = objectPlace(link)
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
export const lastOf = (coverage: Coverage) => coverage.points.find((r) => !r.unreadable)

/** A target's newest finished backup that reads: the one its state rests on. */
const finishedOf = (coverage: Coverage) =>
  coverage.points.find((r) => !r.unreadable && r.outcome !== "running")

/** A namespace row with nothing backing it up would only repeat the provider note. */
export function shownCoverage(coverage: Coverage[]) {
  return coverage.filter(
    (c) => c.target.kind !== "namespace" || c.scheduledBy.length > 0 || c.points.length > 0,
  )
}

/** The targets whose newest finished backup failed, for Needs attention. */
export const failingCoverage = (coverage: Coverage[]) =>
  coverage.filter((c) => c.state === "failing")

/** A target's state as the server worked it out: a pill, or a note when nothing has run. */
export function CoverageState({ coverage }: { coverage: Coverage }) {
  const t = useT()
  const finished = finishedOf(coverage)
  switch (coverage.state) {
    case "unscheduled":
      if (coverage.target.kind === "namespace") break
      return (
        <span className="flex shrink-0 items-center gap-2">
          <StatusPill health="warn" size="sm" dot={false}>
            {finished ? t("backups.unscheduled") : t("backups.none")}
          </StatusPill>
          {finished ? (
            <Ago
              iso={finished.finishedAt ?? finished.startedAt}
              className="type-meta text-muted-foreground"
            />
          ) : null}
        </span>
      )
    case "waiting":
      return (
        <span className="shrink-0 type-meta text-muted-foreground">
          {lastOf(coverage)?.outcome === "running" ? t("backups.running") : t("backups.noRun")}
        </span>
      )
    case "unknown":
      if (!finished) return null
      break
    case "ok":
    case "failing":
      break
  }
  if (!finished) return null
  return (
    <span className="flex shrink-0 items-center gap-2">
      <StatusPill health={outcomeHealth[finished.outcome]} size="sm">
        {t(`backups.${finished.outcome}`)}
      </StatusPill>
      <Ago
        iso={finished.finishedAt ?? finished.startedAt}
        className="type-meta text-muted-foreground"
      />
    </span>
  )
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
  const unreadable = (coverage.unreadable?.length ?? 0) > 0
  return (
    <li className={cn(row, "flex-wrap")}>
      <div className={cn("flex min-w-0 flex-1 flex-col", action && "min-w-48")}>
        <span className="truncate type-mono" translate="no">
          {coverage.target.kind === "namespace" ? t("backups.namespace") : coverage.target.name}
        </span>
        <span className={cn("type-meta text-muted-foreground", !detail && "truncate")}>
          {detail ??
            (unreadable
              ? t("backups.unreadable", (coverage.unreadable ?? []).join(", "))
              : providers.length > 0
                ? providers.join(", ")
                : t("backups.unscheduled"))}
        </span>
      </div>
      <CoverageState coverage={coverage} />
      {action}
    </li>
  )
}

/** A target's own backups, newest first: when, how it went, and the provider's message. */
export function PointList({ points }: { points: Schemas.BackupRun[] }) {
  if (points.length === 0) return null
  return (
    <ul className="flex flex-col pl-3">
      {points.map((r) => (
        <PointRow key={`${r.provider}:${r.name}`} run={r} />
      ))}
    </ul>
  )
}

function PointRow({ run }: { run: Schemas.BackupRun }) {
  const t = useT()
  const note = run.unreadable ?? run.message
  return (
    <li className={row}>
      <span className="shrink-0 type-meta">
        <ObjectName link={run.object}>
          <Ago iso={run.finishedAt ?? run.startedAt} />
        </ObjectName>
      </span>
      <span
        className="min-w-0 flex-1 truncate type-meta text-muted-foreground"
        title={note ?? undefined}
      >
        {note ?? ""}
      </span>
      <StatusPill health={outcomeHealth[run.outcome]} size="sm">
        {t(`backups.${run.outcome}`)}
      </StatusPill>
    </li>
  )
}

export function ProviderNotes({ data }: { data: Schemas.ProjectBackups }) {
  const t = useT()
  const installed = data.providers.filter((p) => p.state === "installed")
  const refused = data.providers.filter((p) => p.state === "refused")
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
