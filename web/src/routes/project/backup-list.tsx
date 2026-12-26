import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
// One list of what a project keeps: a table, and on a narrow screen rows with the same actions.
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Link } from "@tanstack/react-router"
import DatabaseIcon from "~icons/ph/database"
import HardDriveIcon from "~icons/ph/hard-drive"

import * as zeabur from "@/api/zeabur"
import { GateTip, useGate } from "@/components/gate"
import { useDraftPlanner, usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { Schedule } from "@/components/schedule"
import { ServiceIcon } from "@/components/service-icon"
import { StatusDot } from "@/components/status"
import { NotRestorable } from "@/components/volume-restore"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { databaseLink, serviceLink } from "@/lib/place"
import { engineName, ownBackups } from "@/model/databases"
import type { DatabaseRow, DiskRow } from "@/model/project-backups"
import { withoutPod } from "@/model/project-disks"
import type { Health } from "@/model/service"
import { useFirstTarget, useStartBackups } from "@/routes/database/backup-settings"
import { BackUpNow } from "@/routes/database/backups"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"
import { useState } from "react"

type Row = DatabaseRow | DiskRow

interface ListProps {
  project: string
  rows: Row[]
  /** The rows whose failure the page already said once. */
  said: Set<string>
  onOpen: (row: Row, drawer: "restore" | "settings") => void
}

type OneProps = Omit<ListProps, "rows"> & { row: Row }

export function BackupList({ rows, ...props }: ListProps) {
  const t = useT()
  return (
    <>
      <Card className="max-lg:hidden">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{t("data.name")}</TableHead>
              <TableHead>{t("dataBackups.restorableTo")}</TableHead>
              <TableHead>{t("db.backup.schedule")}</TableHead>
              <TableHead>
                <span className="sr-only">{t("data.actions")}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows.map((row) => (
              <TableRow key={row.key}>
                <TableCell>
                  <span className="flex items-center gap-3">
                    <Icon row={row} />
                    <span className="flex min-w-0 flex-col">
                      <Name {...props} row={row} />
                      <Kind row={row} />
                    </span>
                  </span>
                </TableCell>
                <TableCell>
                  <span className="flex items-center gap-2 text-main">
                    <StatusDot health={healthOf(row)} className="shrink-0" />
                    <span className="flex flex-col">
                      <At row={row} />
                      <Note {...props} row={row} />
                    </span>
                  </span>
                </TableCell>
                <TableCell>
                  <Schedules row={row} />
                </TableCell>
                <TableCell className="text-right">
                  <Action {...props} row={row} />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </Card>
      <Card className="lg:hidden">
        {rows.map((row) => (
          <Item key={row.key} {...props} row={row} />
        ))}
      </Card>
    </>
  )
}

function Item(props: OneProps) {
  const { t, locale } = useI18n()
  const { row } = props
  return (
    <ListRow
      as="div"
      leading={<StatusDot health={healthOf(row)} className="shrink-0" />}
      title={<Name {...props} rowLink />}
      description={
        <span className="flex flex-col gap-0.5">
          <Kind row={row} />
          {row.restorableTo ? (
            <span>{t("dataBackups.canRestoreTo", formatDayTime(row.restorableTo, locale))}</span>
          ) : (
            <At row={row} />
          )}
          {row.schedules.length > 0 ? <Schedules row={row} /> : null}
          <Note {...props} />
        </span>
      }
      actions={<Action {...props} />}
    />
  )
}

function healthOf(row: Row): Health {
  const { standing, failing } = row
  const stopped = row.kind === "disk" && row.stopped
  if (standing === "restorable") return failing || stopped ? "warn" : "ok"
  if (standing === "waiting") return failing ? "warn" : "progress"
  return standing === "none" ? "warn" : "idle"
}

function Icon({ row }: { row: Row }) {
  if (row.kind === "disk" && row.disk.kind === "service" && row.disk.users[0])
    return <ServiceIcon service={row.disk.users[0]} size="sm" />
  const Glyph =
    row.kind === "database" || row.disk.kind === "database" ? DatabaseIcon : HardDriveIcon
  return <Glyph aria-hidden="true" className="size-4 shrink-0 text-secondary" />
}

/** The name, which opens what keeps the data. */
function Name({ project, row, rowLink }: OneProps & { rowLink?: boolean }) {
  const link =
    row.kind === "database"
      ? databaseLink(project, row.database, "backups")
      : row.disk.kind === "service" && row.disk.users[0]
        ? serviceLink(project, row.disk.users[0], { tab: "storage" })
        : undefined
  return link ? (
    <Link
      {...link}
      data-slot={rowLink ? "row-link" : undefined}
      className={rowLink ? listRowLinkVariants() : "font-medium wrap-anywhere hover:underline"}
      translate="no"
    >
      {row.name}
    </Link>
  ) : (
    <span className="font-medium wrap-anywhere" translate="no">
      {row.name}
    </span>
  )
}

/** Under the name: the engine, or which disk of the service it is. */
function Kind({ row }: { row: Row }) {
  const t = useT()
  let text: string
  if (row.kind === "database") text = engineName(row.database.engine)
  else if (row.disk.kind === "service")
    text =
      row.disk.disk.claims.length > 1
        ? [row.disk.mount.mountPath, row.claim].join(t("common.sep"))
        : row.disk.mount.mountPath
  else if (withoutPod(row.disk)) text = t("disk.withoutPod")
  else text = t("dataBackups.disk")
  return <span className="type-meta wrap-anywhere text-secondary">{text}</span>
}

function At({ row }: { row: Row }) {
  const { t, locale } = useI18n()
  if (row.restorableTo) return <span>{formatDayTime(row.restorableTo, locale)}</span>
  if (row.standing === "reading")
    return <Skeleton aria-label={t("common.loading")} className="h-4 w-24" />
  if (row.kind === "disk" && row.projectCopy && row.standing === "none")
    return <span>{t("dataBackups.inProject")}</span>
  if (row.kind === "disk" && hasUnrestorable(row))
    return <span>{t("dataBackups.noRestorable")}</span>
  return <span>{t(`dataBackups.${row.standing === "restorable" ? "unknown" : row.standing}`)}</span>
}

/** Backups are stored, and none can be restored now. */
const hasUnrestorable = ({ stored, restorableTo }: DiskRow) =>
  !restorableTo && !!stored && (stored.earlier.length > 0 || stored.keysGone !== undefined)

function Note({ row, said }: OneProps) {
  const t = useT()
  return (
    <>
      {row.failing && !said.has(row.key) ? <NoteLine>{t("dataBackups.failing")}</NoteLine> : null}
      {row.kind === "disk" ? <DiskNotes row={row} /> : null}
    </>
  )
}

function DiskNotes({ row }: { row: DiskRow }) {
  const t = useT()
  return (
    <>
      {hasUnrestorable(row) ? <NotRestorable stored={row.stored} /> : null}
      {row.standing === "none" && row.projectCopy ? (
        <NoteLine>{t("dataBackups.noSeparate")}</NoteLine>
      ) : null}
      {row.stopped ? <NoteLine>{t("dataBackups.stopped")}</NoteLine> : null}
    </>
  )
}

const NoteLine = ({ children }: { children: string }) => (
  <span className="type-meta text-secondary">{children}</span>
)

function Schedules({ row }: { row: Row }) {
  const t = useT()
  if (row.schedules.length === 0) return <span className="text-secondary">—</span>
  return row.schedules.map(({ cron, paused }) => (
    <span key={cron} className="block text-secondary">
      <Schedule cron={cron} />
      {paused ? `${t("common.sep")}${t("backups.paused")}` : null}
    </span>
  ))
}

function Action(props: OneProps) {
  const { row } = props
  return row.kind === "database" ? (
    <DatabaseAction {...props} row={row} />
  ) : (
    <DiskAction {...props} row={row} />
  )
}

function DatabaseAction(props: OneProps & { row: DatabaseRow }) {
  const { row, project, onOpen } = props
  const [offer] = row.offers
  if (offer === "restore")
    return <Restore project={project} row={row} onOpen={onOpen} action="changeDatabases" />
  if (offer === "setUp") return <StartDatabase {...props} />
  return offer === "now" ? (
    <BackUpNow project={project} database={row.database} name={row.name} />
  ) : null
}

function DiskAction({ row, project, onOpen }: OneProps & { row: DiskRow }) {
  const { offers } = row
  return (
    <span className="inline-flex flex-wrap items-center justify-end gap-1.5">
      {offers.includes("restore") ? (
        <Restore project={project} row={row} onOpen={onOpen} action="restoreVolumes" />
      ) : null}
      {offers.includes("setUp") ? <SetUpDisk project={project} row={row} onOpen={onOpen} /> : null}
      {offers.includes("now") ? <DiskNow project={project} row={row} /> : null}
    </span>
  )
}

function Restore({
  project,
  row,
  onOpen,
  action,
}: Pick<OneProps, "project" | "row" | "onOpen"> & {
  action: "changeDatabases" | "restoreVolumes"
}) {
  const t = useT()
  const gate = useGate(project, action)
  return (
    <GateTip gate={gate}>
      <Button
        variant="ghost"
        className={row.offers.length === 1 ? "-me-3" : undefined}
        aria-label={`${t("restore.action")} ${row.name}`}
        onClick={() => onOpen(row, "restore")}
      >
        {t("restore.action")}
      </Button>
    </GateTip>
  )
}

/** With an S3 destination to start with, the plan at once; else the form that asks where. */
function StartDatabase({ project, row, onOpen }: OneProps & { row: DatabaseRow }) {
  const t = useT()
  const { database } = row
  const gate = useGate(project, "changeDatabases")
  const planner = useDraftPlanner(project)
  const { target, known } = useFirstTarget(database)
  const start = useStartBackups(project, database, target)
  const press = () => {
    if (target.destination === undefined || ownBackups(database)) return onOpen(row, "settings")
    const { request, plan } = start()
    planner.ask(request, plan)
  }
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="secondary"
          disabled={!known}
          aria-label={`${t("dbBackups.start")} ${row.name}`}
          onClick={press}
        >
          {t("dbBackups.start")}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}

function SetUpDisk({
  project,
  row,
  onOpen,
}: Pick<OneProps, "project" | "onOpen"> & { row: DiskRow }) {
  const t = useT()
  const gate = useGate(project, "backUpVolumes")
  return (
    <GateTip gate={gate}>
      <Button
        variant="secondary"
        aria-label={`${t("dbBackups.start")} ${row.name}`}
        onClick={() => onOpen(row, "settings")}
      >
        {t("dbBackups.start")}
      </Button>
    </GateTip>
  )
}

function DiskNow({ project, row }: { project: string; row: DiskRow }) {
  const t = useT()
  const gate = useGate(project, "backUpVolumes")
  const planner = usePlanner(project)
  const [failure, setFailure] = useState<unknown>(undefined)
  const press = () => {
    setFailure(undefined)
    void zeabur
      .planVolumeBackupNow(project, row.claim)
      .then(({ changes }) =>
        planner.plan({ title: t("backups.volume.planNow", row.claim), changes }),
      )
      .catch(setFailure)
  }
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="secondary"
          aria-label={`${t("db.backup.now")} ${row.name}`}
          onClick={press}
        >
          {t("db.backup.now")}
        </Button>
      </GateTip>
      {failure ? <Problem error={failure} /> : null}
      {planner.dialog}
    </>
  )
}
