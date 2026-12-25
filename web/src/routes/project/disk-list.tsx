// One list of disks: a table, and on a narrow screen rows with the same actions.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import DatabaseIcon from "~icons/ph/database"
import HardDriveIcon from "~icons/ph/hard-drive"

import { useDiskDeletion } from "@/components/disks/deletion"
import { missingCopies, placeWords, useRoom } from "@/components/disks/words"
import { GroupRow } from "@/components/group"
import { ServiceIcon } from "@/components/service-icon"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { databaseLink, serviceLink } from "@/lib/place"
import type { ProjectDisk } from "@/model/project-disks"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import {
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"

export interface DiskListProps {
  project: string
  disks: ProjectDisk[]
  nameOf: (shown: ProjectDisk) => string
  /** Every disk shares one server: room and place would repeat in each row. */
  shared: boolean
  /** Whether the person may change the project's disks. */
  mayChange: boolean
  onOpen: (key: string) => void
}

export function DiskList(props: DiskListProps) {
  const t = useT()
  const { disks, shared } = props
  return (
    <>
      <TableContainer className="max-lg:hidden">
        <Table variant="ruled">
          <TableHeader>
            <TableRow>
              <TableHead>{t("data.name")}</TableHead>
              {shared ? (
                <TableHead>{t("storage.mountPath")}</TableHead>
              ) : (
                <>
                  <TableHead>{t("disk.fact.room")}</TableHead>
                  <TableHead>{t("disk.fact.place")}</TableHead>
                </>
              )}
              <TableHead>
                <span className="sr-only">{t("data.actions")}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {disks.map((shown) => (
              <DiskRow key={shown.key} {...props} shown={shown} />
            ))}
          </TableBody>
        </Table>
      </TableContainer>
      <Card variant="list" className="lg:hidden">
        {disks.map((shown) => (
          <DiskItem key={shown.key} {...props} shown={shown} />
        ))}
      </Card>
    </>
  )
}

type OneProps = DiskListProps & { shown: ProjectDisk }

function DiskRow(props: OneProps) {
  const { shown, shared } = props
  return (
    <TableRow>
      <TableCell>
        <span className="flex items-center gap-3">
          <DiskIcon shown={shown} />
          <span className="flex min-w-0 flex-col">
            <span className="flex items-center gap-2">
              <DiskName {...props} />
              <Unused shown={shown} />
            </span>
            {shared ? null : <Second shown={shown} />}
          </span>
        </span>
      </TableCell>
      {shared ? (
        <TableCell>{shown.kind === "service" ? <Second shown={shown} /> : "—"}</TableCell>
      ) : (
        <>
          <TableCell>
            <Room shown={shown} />
          </TableCell>
          <TableCell>
            <Place shown={shown} />
          </TableCell>
        </>
      )}
      <TableCell className="text-right">
        <DiskAction {...props} />
      </TableCell>
    </TableRow>
  )
}

function DiskItem(props: OneProps) {
  const { shown, shared } = props
  const room = useRoom()(shown.disk)
  return (
    <GroupRow
      lead={shared ? undefined : <StatusDot health={room.health} className="shrink-0" />}
      title={
        <span className="flex items-center gap-2">
          <DiskName {...props} />
          <Unused shown={shown} />
        </span>
      }
      sub={
        shared ? (
          <Second shown={shown} />
        ) : (
          <span className="flex flex-col">
            <span>{room.room}</span>
            {shown.disk.unlimited && room.note ? <span>{room.note}</span> : null}
            <Place shown={shown} />
          </span>
        )
      }
    >
      <DiskAction {...props} />
    </GroupRow>
  )
}

function DiskIcon({ shown }: { shown: ProjectDisk }) {
  const [first] = shown.kind === "service" ? shown.users : []
  if (first) return <ServiceIcon service={first} size="sm" />
  const Glyph = shown.kind === "database" ? DatabaseIcon : HardDriveIcon
  return <Glyph aria-hidden="true" className="size-4 shrink-0 text-secondary" />
}

/** The name, which opens what uses the disk. */
function DiskName({ project, shown, nameOf }: OneProps) {
  const name = nameOf(shown)
  const link =
    shown.kind === "database"
      ? databaseLink(project, shown.database)
      : shown.kind === "service" && shown.users[0]
        ? serviceLink(project, shown.users[0], { tab: "storage" })
        : undefined
  return link ? (
    <Link {...link} className="font-medium wrap-anywhere hover:underline" translate="no">
      {name}
    </Link>
  ) : (
    <span className="font-medium wrap-anywhere" translate="no">
      {name}
    </span>
  )
}

const Unused = ({ shown }: { shown: ProjectDisk }) => {
  const t = useT()
  return shown.kind === "unused" ? <Badge variant="secondary">{t("resource.unused")}</Badge> : null
}

/** Under the name: the folder a service keeps on it, or the claims of a database. */
function Second({ shown }: { shown: ProjectDisk }) {
  const t = useT()
  let text: ReactNode = null
  if (shown.kind === "service")
    text =
      shown.disk.claims.length > 1
        ? t("data.replicaPath", shown.mount.mountPath, shown.disk.claims.length)
        : shown.mount.mountPath
  else if (shown.kind === "database") text = shown.disk.claims.join(t("common.sep"))
  return text ? (
    <span className="type-meta wrap-anywhere text-secondary" translate="no">
      {text}
    </span>
  ) : null
}

function Room({ shown }: { shown: ProjectDisk }) {
  const { room, health, note } = useRoom()(shown.disk)
  return (
    <span className="flex flex-col text-main">
      <span className="flex items-center gap-2">
        <StatusDot health={health} className="shrink-0" />
        {room}
      </span>
      {shown.disk.unlimited && note ? (
        <span className="type-meta text-secondary">{note}</span>
      ) : null}
    </span>
  )
}

function Place({ shown: { disk } }: { shown: ProjectDisk }) {
  const t = useT()
  if (!disk.place) return <span>—</span>
  const missing = missingCopies(t, disk.place)
  return (
    <span className="flex flex-col text-secondary">
      <span>{placeWords(t, disk.place)}</span>
      {missing ? <span className="text-warn-strong">{missing}</span> : null}
    </span>
  )
}

function DiskAction({ project, shown, nameOf, mayChange, onOpen }: OneProps) {
  const t = useT()
  if (shown.kind === "unused" && mayChange)
    return <RemoveDisk project={project} claim={shown.key} />
  const edits = mayChange && shown.kind === "service" && shown.users[0]?.kind !== "Job"
  const word = edits ? t("common.edit") : t("common.view")
  return (
    <Button
      variant="ghost"
      size="sm"
      aria-label={`${word} ${nameOf(shown)}`}
      onClick={() => onOpen(shown.key)}
    >
      {word}
    </Button>
  )
}

function RemoveDisk({ project, claim }: { project: string; claim: string }) {
  const t = useT()
  const deletion = useDiskDeletion(project, claim, { type: "root" })
  return (
    <>
      <Button
        variant="ghost"
        size="sm"
        aria-label={`${t("data.delete")} ${claim}`}
        onClick={deletion.start}
      >
        {t("data.delete")}
      </Button>
      {deletion.dialog}
    </>
  )
}
