import { Section } from "@zeabur-oss/design-system/components/section"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
// What deleting a project takes and what stays, shown in its plan. "Back up first" swaps the plan
// for a backup's; the person comes back to delete once it has run.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import WarningIcon from "~icons/ph/warning"

import { reading, type Schemas } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { CoverageState, lastOf, useBackups, type Coverage } from "@/components/backups"
import { DocsLink } from "@/components/docs-link"
import { bounded } from "@/components/plan/groups"
import type { PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"

import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { backUpNowSummary } from "@/model/databases"
import {
  backupFates,
  dataFate,
  type DataFate,
  lastClusterBackup,
  recentBackup,
  restoreAfterDeletion,
  volumeFates,
} from "@/model/project-deletion"
import { scheduleOf } from "@/model/volume-backups"

type DeletesProject = Extract<Schemas.PlanWarning, { type: "deletesProject" }>
type Target = Schemas.BackupTarget

const FATE_TEXT = {
  deleted: "deletion.dataDeletedOf",
  kept: "deletion.dataKept",
  unknown: "deletion.dataUnknown",
} as const satisfies Record<DataFate, string>

function coverageOf(data: Schemas.ProjectBackups | undefined, target: Target): Coverage {
  const found = data?.coverage.find(
    (c) => c.target.kind === target.kind && c.target.name === target.name,
  )
  return (
    found ?? { target, state: "unknown", scheduledBy: [], points: [], backedUp: false, errors: [] }
  )
}

/** What happens to the data of the volumes: one sentence when all of it is deleted, else which is
 * deleted, kept or not known. */
function volumesText(t: Translate, volumes: Schemas.VolumeDeletion[]): string | undefined {
  const fates = volumeFates(volumes)
  if (fates.length === 0) return undefined
  if (fates.every(({ fate }) => fate === "deleted")) return t("deletion.dataDeleted")
  return fates
    .map(({ fate, claims }) => t(FATE_TEXT[fate], bounded(t, claims).text))
    .join(t("common.gap"))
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

function BackupAlerts({ deletion }: { deletion: DeletesProject }) {
  const t = useT()
  const { going, unknown } = backupFates(deletion.backups)
  return (
    <>
      {going.map((g) => (
        <Alert key={g.keptIn}>{t("deletion.backupsGo", backupNames(t, g.backups), g.keptIn)}</Alert>
      ))}
      {unknown.length > 0 ? (
        <Alert>{t("deletion.backupsUnknown", backupNames(t, unknown))}</Alert>
      ) : null}
      {deletion.projectBackupUnknown ? <Alert>{t("deletion.projectBackupUnknown")}</Alert> : null}
    </>
  )
}

/** The backups that are left of the project, as a row; none when nothing of it is kept. */
function RestoreRow({ project, backups }: { project: string; backups: Schemas.BackupDeletion[] }) {
  const t = useT()
  const { locale } = useI18n()
  const { data } = useBackups(project)
  switch (restoreAfterDeletion(backups)) {
    case "project": {
      const at = lastClusterBackup(data)
      return (
        <ListRow
          as="div"
          title={t("deletion.clusterBackup")}
          description={
            at ? t("deletion.lastAndWhere", formatDayTime(at, locale)) : t("deletion.restoreWhere")
          }
          actions={
            <Link to="/cluster/backups" className={buttonVariants({ variant: "secondary" })}>
              {t("deletion.openBackups")}
            </Link>
          }
        />
      )
    }
    case "s3":
      return (
        <ListRow
          as="div"
          title={t("deletion.s3Stays")}
          description={t("deletion.restoreFromS3")}
          actions={
            <DocsLink page="configure/delete-project">{t("deletion.restoreSteps")}</DocsLink>
          }
        />
      )
    case undefined:
      return null
  }
}

function StayingBackups({ staying }: { staying: Schemas.BackupDeletion[] }) {
  const t = useT()
  if (staying.length === 0) return null
  return (
    <p className="type-meta text-secondary">
      {t("deletion.staysBackups", backupNames(t, staying))}
      {staying.some((b) => b.kind === "volume")
        ? t("common.gap") + t("deletion.resticPassword")
        : null}
    </p>
  )
}

/** The plan's deletion of the project. */
export function ProjectDeletion({
  project,
  deletion,
  reopen,
}: {
  project: string
  deletion: DeletesProject
  reopen: (ask: PlanAsk) => void
}) {
  const t = useT()
  const backupsRead = reading(useBackups(project))
  const databasesRead = reading(useQuery(databasesQuery(project)))
  const backups = backupsRead.state === "known" ? backupsRead.data : undefined
  const databases = databasesRead.state === "known" ? databasesRead.data.items : []
  const unread = [backupsRead, databasesRead].find((read) => read.state === "failed")
  const { staying } = backupFates(deletion.backups)
  const [failure, setFailure] = useState<unknown>(undefined)
  const backUpButton = (onClick: () => void) => (
    <Button variant="secondary" onClick={onClick}>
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
  const at = (kind: Target["kind"], name: string) => coverageOf(backups, { kind, name })
  // A database's own volumes are backed up with it, and have no row in `backups`.
  const covered = deletion.volumes.filter(
    (v) =>
      ["deleted", "unknown"].includes(dataFate(v) ?? "") &&
      (!backups ||
        backups.coverage.some((c) => c.target.kind === "volume" && c.target.name === v.claim)),
  )
  const stores = [
    ...deletion.databases.map(({ name }) => {
      const coverage = at("database", name)
      return { key: `database/${name}`, name, coverage, action: databaseAction(name, coverage) }
    }),
    ...covered.map(({ claim }) => {
      const coverage = at("volume", claim)
      return {
        key: `volume/${claim}`,
        name: claim,
        coverage,
        action: volumeAction(claim, coverage),
      }
    }),
  ].filter(({ coverage }) => !recentBackup(lastOf(coverage)))
  const services = [...deletion.services, ...deletion.databases].map((s) => s.name)
  return (
    <div className="flex flex-col gap-4">
      <Card>
        {services.length > 0 ? (
          <ListRow
            as="div"
            title={t("deletion.services", services.length)}
            description={<span translate="no">{bounded(t, services).text}</span>}
          />
        ) : null}
        {deletion.volumes.length > 0 ? (
          <ListRow
            as="div"
            title={t("deletion.volumes", deletion.volumes.length)}
            description={volumesText(t, deletion.volumes)}
          />
        ) : null}
        <ListRow as="div" title={t("deletion.config")} description={t("deletion.configHint")} />
        {deletion.toolsPods.length > 0 ? (
          <ListRow
            as="div"
            title={t("deletion.toolsPods")}
            description={t("deletion.toolsPodsHint")}
          />
        ) : null}
        <RestoreRow project={project} backups={deletion.backups} />
      </Card>
      {unread ? <Problem error={unread.error} /> : null}
      {backups && stores.length > 0 ? (
        <Section title={t("deletion.notBackedUp")}>
          <Card>
            {stores.map(({ key, name, coverage, action }) => (
              <ListRow
                as="div"
                key={key}
                title={
                  <span translate="no" className="type-mono">
                    {name}
                  </span>
                }
                actions={
                  <>
                    <CoverageState coverage={coverage} />
                    {action}
                  </>
                }
              />
            ))}
          </Card>
        </Section>
      ) : null}
      {failure ? <Problem error={failure} /> : null}
      <BackupAlerts deletion={deletion} />
      <StayingBackups staying={staying} />
      <p className="type-meta text-secondary">{t("deletion.addedLater")}</p>
    </div>
  )
}
