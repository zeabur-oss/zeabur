// What deleting a project takes and what stays, shown in its plan. "Back up first" swaps the plan
// for a backup's; the person comes back to delete once it has run.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { CoverageRow, lastOf, useBackups, type Coverage } from "@/components/backups"
import { DocsLink } from "@/components/docs-link"
import { bounded } from "@/components/plan/groups"
import type { PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useT, type Translate } from "@/i18n"
import { backUpNowSummary } from "@/model/databases"
import {
  backupFates,
  dataFate,
  projectDeletionOf,
  recentBackup,
  restoreAfterDeletion,
} from "@/model/project-deletion"
import { scheduleOf } from "@/model/volume-backups"

type DeletesProject = Extract<Schemas.PlanWarning, { type: "deletesProject" }>
type Target = Schemas.BackupTarget

function coverageOf(data: Schemas.ProjectBackups | undefined, target: Target): Coverage {
  const found = data?.coverage.find(
    (c) => c.target.kind === target.kind && c.target.name === target.name,
  )
  return (
    found ?? { target, state: "unknown", scheduledBy: [], points: [], backedUp: false, errors: [] }
  )
}

function fateText(t: Translate, volume: Schemas.VolumeDeletion): string {
  switch (dataFate(volume)) {
    case "deleted":
      return t("deletion.dataDeleted")
    case "kept":
      return volume.volume ? t("deletion.dataKept", volume.volume) : t("deletion.dataKeptUnbound")
    case "unknown":
      return t("deletion.dataUnknown")
  }
}

function backupNames(t: Translate, list: Schemas.BackupDeletion[]): string {
  return bounded(
    t,
    list.map((b) => (b.kind === "project" ? t("deletion.thisProject") : b.name)),
  ).text
}

function Alert({ children }: { children: ReactNode }) {
  return (
    <p className="type-meta flex gap-1.5 text-destructive" role="alert">
      <WarningIcon aria-hidden="true" className="mt-0.5 shrink-0" />
      <span>{children}</span>
    </p>
  )
}

function BackupAlerts({ backups }: { backups: Schemas.BackupDeletion[] }) {
  const t = useT()
  const { going, unknown } = backupFates(backups)
  return (
    <>
      {going.map((g) => (
        <Alert key={g.keptIn}>{t("deletion.backupsGo", backupNames(t, g.backups), g.keptIn)}</Alert>
      ))}
      {unknown.length > 0 ? (
        <Alert>{t("deletion.backupsUnknown", backupNames(t, unknown))}</Alert>
      ) : null}
    </>
  )
}

function RestoreLine({ backups }: { backups: Schemas.BackupDeletion[] }) {
  const t = useT()
  switch (restoreAfterDeletion(backups)) {
    case "project":
      return (
        <p className="type-meta text-muted-foreground">
          {t("deletion.restore", t("clusterBackups.restoreGoneAction"))}
          {t("common.gap")}
          <Link to="/cluster/backups" className="text-foreground hover:underline">
            {t("deletion.openBackups")}
          </Link>
        </p>
      )
    case "s3":
      return (
        <>
          <p className="type-meta text-muted-foreground">{t("deletion.restoreFromS3")}</p>
          <DocsLink page="configure/delete-project">{t("deletion.restoreSteps")}</DocsLink>
        </>
      )
    case undefined:
      return null
  }
}

function StayingBackups({ staying }: { staying: Schemas.BackupDeletion[] }) {
  const t = useT()
  if (staying.length === 0) return null
  return (
    <>
      <p className="type-meta text-muted-foreground">
        {t("deletion.staysBackups", backupNames(t, staying))}
      </p>
      {staying.some((b) => b.kind === "volume") ? (
        <p className="type-meta text-muted-foreground">{t("deletion.resticPassword")}</p>
      ) : null}
    </>
  )
}

/** The plan's deletion of the project, when it has one. */
export function ProjectDeletion({
  project,
  plan,
  reopen,
}: {
  project: string
  plan: Schemas.PlanResponse
  reopen: (ask: PlanAsk) => void
}) {
  const deletion = projectDeletionOf(plan.warnings)
  return deletion ? <Deletion project={project} deletion={deletion} reopen={reopen} /> : null
}

function Deletion({
  project,
  deletion,
  reopen,
}: {
  project: string
  deletion: DeletesProject
  reopen: (ask: PlanAsk) => void
}) {
  const t = useT()
  const backups = useBackups(project).data
  const databases = useQuery(databasesQuery(project)).data?.items ?? []
  const { staying } = backupFates(deletion.backups)
  const [failure, setFailure] = useState<unknown>(undefined)
  const backUpButton = (onClick: () => void) => (
    <Button variant="outline" size="xs" onClick={onClick}>
      <ArchiveIcon aria-hidden="true" data-icon="inline-start" />
      {t("deletion.backUpFirst")}
    </Button>
  )
  const databaseAction = (name: string, coverage: Coverage): ReactNode => {
    const database = databases.find((d) => d.name === name)
    if (recentBackup(lastOf(coverage)) || !database) return null
    if (!database.backupAbilities?.onDemand || !database.backups.ready) return null
    return backUpButton(() => {
      setFailure(undefined)
      void zeabur
        .planDatabaseBackupNow(project, database.engine, database.name)
        .then(({ changes }) =>
          reopen({
            title: t("db.backup.planNow", database.name),
            changes,
            summary: backUpNowSummary(t, database),
          }),
        )
        .catch(setFailure)
    })
  }
  const volumeAction = (claim: string, coverage: Coverage): ReactNode => {
    const schedule = backups ? scheduleOf(backups, claim) : undefined
    if (recentBackup(lastOf(coverage)) || !schedule || schedule.error) return null
    return backUpButton(() => {
      setFailure(undefined)
      void zeabur
        .planVolumeBackupNow(project, claim)
        .then(({ changes }) => reopen({ title: t("deletion.backUpVolume", claim), changes }))
        .catch(setFailure)
    })
  }
  return (
    <div className="mt-4 flex flex-col gap-4">
      <section className="flex flex-col gap-1" aria-labelledby="deletion-goes">
        <h3 id="deletion-goes" className="type-label">
          {t("deletion.goes")}
        </h3>
        {deletion.services.length > 0 ? (
          <p className="type-meta text-muted-foreground">
            {t(
              "deletion.services",
              bounded(
                t,
                deletion.services.map((s) => s.name),
              ).text,
            )}
          </p>
        ) : null}
        {deletion.databases.length + deletion.volumes.length > 0 ? (
          <ul className="flex flex-col">
            {deletion.databases.map((d) => {
              const coverage = coverageOf(backups, { kind: "database", name: d.name })
              return (
                <CoverageRow
                  key={`${d.kind}/${d.name}`}
                  coverage={coverage}
                  detail={t("deletion.database", d.kind)}
                  action={databaseAction(d.name, coverage)}
                />
              )
            })}
            {deletion.volumes.map((v) => {
              const coverage = coverageOf(backups, { kind: "volume", name: v.claim })
              return (
                <CoverageRow
                  key={v.claim}
                  coverage={coverage}
                  detail={fateText(t, v)}
                  action={volumeAction(v.claim, coverage)}
                />
              )
            })}
          </ul>
        ) : null}
        {failure ? <Problem error={failure} /> : null}
        {deletion.toolsPods.length > 0 ? (
          <p className="type-meta text-muted-foreground">{t("deletion.toolsPods")}</p>
        ) : null}
        <p className="type-meta text-muted-foreground">{t("deletion.addedLater")}</p>
        <BackupAlerts backups={deletion.backups} />
      </section>
      <section className="flex flex-col gap-1" aria-labelledby="deletion-stays">
        <h3 id="deletion-stays" className="type-label">
          {t("deletion.stays")}
        </h3>
        <StayingBackups staying={staying} />
        <p className="type-meta text-muted-foreground">{t("deletion.staysOutside")}</p>
        <RestoreLine backups={deletion.backups} />
      </section>
    </div>
  )
}
