// What the whole project can come back to, what that does not hold, and who restores it.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { reading, isStatus, type Schemas } from "@/api/client"
import { clusterBackupsQuery } from "@/api/queries"
import { GroupRow } from "@/components/group"
import { StatusDot } from "@/components/status"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { outcomeHealth } from "@/model/backup-state"
import type { DatabaseRow, DiskRow } from "@/model/project-backups"
import type { Health } from "@/model/service"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

type Data = Schemas.ProjectBackups

export function WholeProject({
  project,
  data,
  rows,
}: {
  project: string
  data: Data | undefined
  rows: (DatabaseRow | DiskRow)[]
}) {
  const t = useT()
  const { title, health, sub } = useWhole(project, data, rows)
  return (
    <section className="flex flex-col gap-3">
      <SectionHeader title={t("dataBackups.whole")} />
      <Card variant="list">
        <GroupRow lead={<StatusDot health={health} className="shrink-0" />} title={title} sub={sub}>
          <WholeAction cluster={data?.cluster} />
        </GroupRow>
      </Card>
    </section>
  )
}

function useWhole(project: string, data: Data | undefined, rows: (DatabaseRow | DiskRow)[]) {
  const { t, locale } = useI18n()
  const cluster = data?.cluster
  const own = data?.coverage.find((c) => c.target.kind === "namespace" && c.target.name === project)
  if (!cluster)
    return { title: t("dataBackups.wholeUnknown"), health: "idle" as const, sub: undefined }
  if (cluster.type === "noVelero" || cluster.type === "notCovered")
    return {
      title: t("dataBackups.notBackedUp"),
      health: "warn" as const,
      sub: t("dataBackups.wholeNone"),
    }
  const outcome = cluster.type === "last" ? cluster.outcome : undefined
  return standingWords(t, locale, own?.restorableTo ?? undefined, outcome, holds(t, rows))
}

/** A newest backup that did not succeed: what happened, not what to restore. */
const unsettled = {
  unknown: "dataBackups.wholeUnknown",
  partiallyFailed: "clusterBackups.history.partial",
  failed: "dataBackups.wholeFailed",
  running: "clusterBackups.cause.running",
} as const

function standingWords(
  t: Translate,
  locale: string,
  to: string | undefined,
  outcome: Schemas.BackupOutcome | undefined,
  held: string,
): { title: string; health: Health; sub: string | undefined } {
  if (!outcome) return { title: t("dataBackups.waiting"), health: "progress", sub: undefined }
  const time = to ? formatDayTime(to, locale) : undefined
  if (outcome === "succeeded")
    return {
      title: time ? t("dataBackups.canRestoreTo", time) : t("backups.succeeded"),
      health: "ok",
      sub: held,
    }
  const sub = time ? t("dataBackups.canRestoreToWith", time, held) : undefined
  return { title: t(unsettled[outcome]), health: outcomeHealth[outcome], sub }
}

/** What the whole-project backup copies: the files of a disk only where the server says so. */
function holds(t: Translate, rows: (DatabaseRow | DiskRow)[]): string {
  const disks = rows.filter((row) => row.kind === "disk")
  const left = [...new Set(disks.filter((row) => !row.projectCopy).map((row) => row.name))]
  const files =
    left.length > 0
      ? t("dataBackups.holdsBut", t("common.list", left))
      : t(disks.length > 0 ? "dataBackups.holdsDisks" : "dataBackups.holds")
  return rows.some((row) => row.kind === "database")
    ? files + t("common.gap") + t("dataBackups.databasesApart")
    : files
}

/** Restoring is done with the cluster's backups, by who may create a restore there. */
function WholeAction({ cluster }: { cluster: Data["cluster"] }) {
  const t = useT()
  const read = reading(useQuery({ ...clusterBackupsQuery, retry: false, refetchInterval: false }))
  if (read.state === "loading") return null
  // Another failure says nothing about the rights; the cluster's page says why.
  const may = read.state === "failed" ? !isStatus(read.error, 403) : !read.data.canRestore.denied
  const restorable = cluster?.type === "last"
  if (!may)
    return <span className="max-w-64 type-meta text-secondary">{t("dataBackups.askAdmin")}</span>
  return (
    <Link to="/cluster/backups" className={buttonVariants({ variant: "outline", size: "sm" })}>
      {t(restorable ? "dataBackups.restoreProject" : "clusterBackups.project.open")}
    </Link>
  )
}
