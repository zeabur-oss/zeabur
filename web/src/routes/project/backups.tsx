// The backups of a project: one cause once, each database and disk with one action, and what the
// whole project can come back to.
import { Link, useNavigate } from "@tanstack/react-router"
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import DatabaseIcon from "~icons/ph/database"

import type { Schemas } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import { useBackups } from "@/components/backups"
import { OpenComponentButton } from "@/components/component-installs"
import { useGate } from "@/components/gate"
import { GroupRow } from "@/components/group"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { RestoreVolumeDrawer, VolumeRestores } from "@/components/volume-restore"
import { ScheduleDrawer } from "@/components/volume-backups"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { serviceLink } from "@/lib/place"
import {
  backupRows,
  outages,
  type DatabaseRow,
  type DiskRow,
  type Outage,
} from "@/model/project-backups"
import type { Project } from "@/model/service"
import { backupUser, k8upOf } from "@/model/volume-backups"
import { BackupSettings } from "@/routes/database/backup-settings"
import { startable } from "@/routes/database/backups"
import { DatabaseRestore, DatabaseRestores } from "@/routes/database/restore"
import { BackupList } from "@/routes/project/backup-list"
import { WholeProject } from "@/routes/project/backup-whole"
import { FilterBox } from "@/routes/project/filter-box"
import { useProjectDisks } from "@/routes/project/use-project-disks"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import {
  Empty,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

/** From this many rows on there is a filter. */
const FILTERED = 8

type Row = DatabaseRow | DiskRow

/** The drawer that is open, by the row it is for. */
type Opened = { key: string; drawer: "restore" | "settings" }

function useRows(project: string, data: Project, unreadable: Schemas.Status[]) {
  const disks = useProjectDisks(project, data, unreadable)
  const databases = useQuery(databasesQuery(project))
  const backups = useBackups(project)
  const rows = backupRows({
    data: backups.data,
    databases: databases.data?.items ?? [],
    disks: disks.disks,
    startable,
  })
  const complete = disks.complete && !backups.isError && (backups.data?.errors.length ?? 0) === 0
  return {
    rows,
    data: backups.data,
    pending: disks.pending || backups.isPending,
    complete,
    error: backups.error ?? disks.error,
  }
}

export function Backups({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  const t = useT()
  const read = useRows(project, data, unreadable)
  const [opened, setOpened] = useState<Opened>()
  const [restored, setRestored] = useState<string[]>([])
  const [query, setQuery] = useState("")
  if (read.pending) return <LoadingRows label={t("common.loading")} rows={4} />
  const { rows } = read
  const stopped = outages(rows)
  const needle = query.trim().toLowerCase()
  const found = rows.filter((row) => !needle || row.name.toLowerCase().includes(needle))
  const open = (row: Row, drawer: Opened["drawer"]) => {
    setOpened({ key: row.key, drawer })
    if (row.kind === "disk" && drawer === "restore") setRestored((all) => [...all, row.claim])
  }
  return (
    <div className="flex flex-col gap-8">
      {read.error ? <Problem error={read.error} /> : null}
      {read.complete ? null : <p className="type-body text-secondary">{t("dataBackups.unread")}</p>}
      <Causes project={project} outages={stopped} rows={rows} data={read.data} onOpen={open} />
      <Restores project={project} rows={rows} restored={restored} />
      <section className="flex flex-col gap-3">
        <SectionHeader title={t("dataBackups.list")} />
        {rows.length >= FILTERED ? (
          <FilterBox value={query} onChange={setQuery} label={t("dataBackups.filter")} slash />
        ) : null}
        {rows.length === 0 ? (
          read.complete ? (
            <NoData />
          ) : null
        ) : found.length === 0 ? (
          <p className="type-body text-secondary">{t("dataBackups.noMatch")}</p>
        ) : (
          <BackupList
            project={project}
            rows={found}
            said={new Set(stopped.flatMap((o) => o.rows.map((row) => row.key)))}
            onOpen={open}
          />
        )}
      </section>
      <WholeProject project={project} data={read.data} rows={rows} />
      <Drawers
        project={project}
        data={data}
        row={rows.find((row) => row.key === opened?.key)}
        drawer={opened?.drawer}
        onClose={() => setOpened(undefined)}
      />
    </div>
  )
}

/** What a restore started elsewhere or here left to do. */
function Restores({
  project,
  rows,
  restored,
}: {
  project: string
  rows: Row[]
  restored: string[]
}) {
  return (
    <div className="flex flex-col gap-3 empty:hidden">
      {rows.map((row) =>
        row.kind === "database" ? (
          <DatabaseRestores key={row.key} project={project} database={row.database} />
        ) : restored.includes(row.claim) ? (
          <VolumeRestores
            key={row.key}
            project={project}
            claim={row.claim}
            service={row.disk.kind === "service" ? row.disk.users[0] : undefined}
          />
        ) : null,
      )}
    </div>
  )
}

/** One line for each cause that stops several backups, with its next step. */
function Causes({
  project,
  outages: stopped,
  rows,
  data,
  onOpen,
}: {
  project: string
  outages: Outage[]
  rows: Row[]
  data: Schemas.ProjectBackups | undefined
  onOpen: (row: Row, drawer: Opened["drawer"]) => void
}) {
  const t = useT()
  const uninstalled = rows.filter((row) => row.uninstalled)
  if (stopped.length === 0 && uninstalled.length === 0) return null
  const k8up = data && k8upOf(data)?.component
  return (
    <Card variant="list">
      {stopped.map((outage) => (
        <OutageLine key={outage.location} project={project} outage={outage} onOpen={onOpen} />
      ))}
      {uninstalled.length > 0 ? (
        <GroupRow
          lead={<StatusDot health="warn" className="shrink-0" />}
          title={t("dataBackups.notInstalled")}
          sub={t(
            "dataBackups.affects",
            t(
              "common.list",
              uninstalled.map((row) => row.name),
            ),
          )}
        >
          {uninstalled.every((row) => row.kind === "disk") && k8up ? (
            <OpenComponentButton id={k8up.id} className={buttonVariants({ size: "sm" })}>
              {t("backups.seeComponents")}
            </OpenComponentButton>
          ) : (
            <Link to="/cluster/components" className={buttonVariants({ size: "sm" })}>
              {t("backups.seeComponents")}
            </Link>
          )}
        </GroupRow>
      ) : null}
    </Card>
  )
}

function OutageLine({
  project,
  outage: { location, since, rows },
  onOpen,
}: {
  project: string
  outage: Outage
  onOpen: (row: Row, drawer: Opened["drawer"]) => void
}) {
  const { t, locale } = useI18n()
  const navigate = useNavigate()
  const names = t(
    "common.list",
    rows.map((row) => row.name),
  )
  const database = rows.find((row) => row.kind === "database")
  const service = rows.find((row) => row.kind === "disk" && row.disk.kind === "service")
  const check = () => {
    if (database) return onOpen(database, "settings")
    if (service?.kind === "disk" && service.disk.kind === "service" && service.disk.users[0])
      void navigate(serviceLink(project, service.disk.users[0], { tab: "storage" }))
  }
  return (
    <GroupRow
      lead={<StatusDot health="warn" className="shrink-0" />}
      title={t("dataBackups.outage", location)}
      sub={[
        since ? t("dataBackups.since", formatDayTime(since, locale)) : undefined,
        t("dataBackups.affects", names),
      ]
        .filter(Boolean)
        .join(t("common.gap"))}
    >
      {database || service ? (
        <Button size="sm" onClick={check}>
          {t("dataBackups.check")}
        </Button>
      ) : null}
    </GroupRow>
  )
}

function Drawers({
  project,
  data,
  row,
  drawer,
  onClose,
}: {
  project: string
  data: Project
  row: Row | undefined
  drawer: Opened["drawer"] | undefined
  onClose: () => void
}) {
  if (!row) return null
  if (row.kind === "database") {
    const props = { project, database: row.database, onClose }
    return drawer === "restore" ? <DatabaseRestore {...props} /> : <BackupSettings {...props} />
  }
  return <DiskDrawer project={project} data={data} row={row} drawer={drawer} onClose={onClose} />
}

function DiskDrawer({
  project,
  data,
  row,
  drawer,
  onClose,
}: {
  project: string
  data: Project
  row: DiskRow
  drawer: Opened["drawer"] | undefined
  onClose: () => void
}) {
  const navigate = useNavigate()
  const gate = useGate(project, "restoreVolumes")
  const { disk, claim } = row
  const service = disk.kind === "service" ? disk.users[0] : undefined
  if (drawer === "restore")
    return gate.open ? (
      <RestoreVolumeDrawer
        project={project}
        service={service}
        claim={claim}
        mount={disk.kind === "service" ? disk.mount : undefined}
        onClose={onClose}
      />
    ) : null
  const security =
    service && data.services.includes(service)
      ? () =>
          void navigate({ ...serviceLink(project, service, { tab: "settings" }), hash: "security" })
      : undefined
  return (
    <ScheduleDrawer
      project={project}
      claim={claim}
      user={backupUser(service ?? {})}
      onClose={onClose}
      onSecurity={security}
    />
  )
}

function NoData() {
  const t = useT()
  return (
    <Empty variant="outline">
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <DatabaseIcon aria-hidden="true" />
        </EmptyMedia>
        <EmptyTitle>{t("dataBackups.none.data")}</EmptyTitle>
      </EmptyHeader>
    </Empty>
  )
}
