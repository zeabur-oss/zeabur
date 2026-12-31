// The backups of a project: one cause once, each database and disk with one action, and what the
// whole project can come back to.
import { FilterField } from "@/components/filter-field"
import { Link, useNavigate } from "@tanstack/react-router"
import { useState } from "react"
import DatabaseIcon from "~icons/ph/database"

import { isStatus, toProblem, type Schemas } from "@/api/client"
import { OpenComponentButton } from "@/components/component-installs"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { useGate } from "@/components/gate"
import { GroupRow } from "@/components/group"
import { LoadingRows } from "@/components/page"
import { Refused, UnreadKinds } from "@/components/refused"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { RestoreRows } from "@/components/restore-rows"
import { RestoreVolumeDrawer, VolumeRestoreRows } from "@/components/volume-restore"
import { ScheduleDrawer } from "@/components/volume-backups"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { serviceLink } from "@/lib/place"
import { outages, type DatabaseRow, type DiskRow, type Outage } from "@/model/project-backups"
import { mountOf } from "@/model/project-disks"
import type { Project, Service } from "@/model/service"
import { backupUser, k8upOf } from "@/model/volume-backups"
import { BackupSettings } from "@/components/database-backup/settings"
import { DatabaseRestore, DatabaseRestores } from "@/components/database-backup/restore"
import { BackupList } from "@/routes/project/backup-list"
import { WholeProject } from "@/routes/project/backup-whole"
import { useBackupRows } from "@/routes/project/use-backup-rows"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

/** From this many rows on there is a filter. */
const FILTERED = 8

type Row = DatabaseRow | DiskRow

/** The drawer that is open, by the row it is for. */
type Opened = { key: string; drawer: "restore" | "settings" }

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
  const read = useBackupRows(project, data, unreadable)
  const [opened, setOpened] = useState<Opened>()
  const [query, setQuery] = useState("")
  if (read.pending) return <LoadingRows label={t("common.loading")} rows={4} />
  const { rows } = read
  const stopped = outages(rows)
  const needle = query.trim().toLowerCase()
  const found = rows.filter((row) => !needle || row.name.toLowerCase().includes(needle))
  const open = (row: Row, drawer: Opened["drawer"]) => setOpened({ key: row.key, drawer })
  return (
    <div className="flex flex-col gap-8">
      {isStatus(read.error, 403) ? (
        <Refused
          refusal={toProblem(read.error)}
          what={t("refused.see", t("refused.backups"))}
          line
        />
      ) : read.error ? (
        <Problem error={read.error} />
      ) : null}
      <UnreadKinds errors={read.errors} />
      <Causes project={project} outages={stopped} rows={rows} data={read.data} onOpen={open} />
      <Restores
        project={project}
        services={data.services}
        rows={rows}
        databases={read.databases}
        restores={read.restores}
      />
      <section className="flex flex-col gap-3">
        <SectionHeader title={t("dataBackups.list")} />
        {rows.length >= FILTERED ? (
          <FilterField
            wide
            value={query}
            onChange={setQuery}
            label={t("dataBackups.filter")}
            slash
          />
        ) : null}
        {rows.length === 0 ? (
          read.complete ? (
            <NoData />
          ) : null
        ) : found.length === 0 ? (
          <NothingFound
            title={t("dataBackups.noMatch")}
            query={query}
            onClear={() => setQuery("")}
          />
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
        stored={read.stored}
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
  services,
  rows,
  databases,
  restores,
}: {
  project: string
  services: readonly Service[]
  rows: Row[]
  databases: DatabaseRow["database"][]
  restores?: Map<string, Schemas.VolumeRestores>
}) {
  return (
    <RestoreRows>
      {rows.map((row) =>
        row.kind === "database" ? (
          <DatabaseRestores
            all={databases}
            key={row.key}
            project={project}
            database={row.database}
          />
        ) : (
          <VolumeRestoreRows
            data={restores?.get(row.claim)}
            key={row.key}
            project={project}
            claim={row.claim}
            service={mountOf(row.disk, services)?.service}
          />
        ),
      )}
    </RestoreRows>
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
  outages: Outage<DatabaseRow | DiskRow>[]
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
  outage: Outage<DatabaseRow | DiskRow>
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
  stored,
  project,
  data,
  row,
  drawer,
  onClose,
}: {
  project: string
  data: Project
  row: Row | undefined
  stored: ReturnType<typeof useBackupRows>["stored"]
  drawer: Opened["drawer"] | undefined
  onClose: () => void
}) {
  if (!row) return null
  if (row.kind === "database") {
    const props = { project, database: row.database, onClose }
    return drawer === "restore" ? <DatabaseRestore {...props} /> : <BackupSettings {...props} />
  }
  return (
    <DiskDrawer
      stored={stored}
      project={project}
      data={data}
      row={row}
      drawer={drawer}
      onClose={onClose}
    />
  )
}

function DiskDrawer({
  stored,
  project,
  data,
  row,
  drawer,
  onClose,
}: {
  project: string
  data: Project
  row: DiskRow
  stored: ReturnType<typeof useBackupRows>["stored"]
  drawer: Opened["drawer"] | undefined
  onClose: () => void
}) {
  const navigate = useNavigate()
  const gate = useGate(project, "restoreVolumes")
  const { disk, claim } = row
  const { service, mount } = mountOf(disk, data.services) ?? {}
  if (drawer === "restore")
    return gate.open ? (
      <RestoreVolumeDrawer
        read={stored.data?.get(claim)}
        error={stored.error}
        project={project}
        service={service}
        claim={claim}
        mount={mount}
        onClose={onClose}
      />
    ) : null
  const security = service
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
    <EmptyPage
      icon={DatabaseIcon}
      title={t("dataBackups.none.data")}
      text={t("dataBackups.none.why")}
    />
  )
}
