// One list of disks: a table, and on a narrow screen rows with the same actions.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import DatabaseIcon from "~icons/ph/database"
import HardDriveIcon from "~icons/ph/hard-drive"

import { useDiskDeletion } from "@/components/disks/deletion"
import { missingCopies, placeWords, useRoom } from "@/components/disks/words"
import { useGate } from "@/components/gate"
import { GroupRow } from "@/components/group"
import { ServiceIcon } from "@/components/service-icon"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatDate } from "@/lib/format"
import { databaseLink, serviceLink } from "@/lib/place"
import { withoutPod, type ListedDisk } from "@/model/project-disks"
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

/** Where one disk of a list is. */
export interface DiskAt {
  project: string
  /** Its project as the list says it, when the list has disks of several. */
  label?: string
  /** A component's: listed, with nothing to do on it here. */
  component?: boolean
}

export interface DiskListProps<D extends ListedDisk = ListedDisk> {
  disks: D[]
  nameOf: (shown: ListedDisk) => string
  /** Every disk shares one server: room and place would repeat in each row. */
  shared: boolean
  at: (shown: D) => DiskAt
  /** The list has disks of several projects: a column says which, and what the person may change in
   * each is read only when a disk is opened. */
  projects?: boolean
  onOpen: (shown: D) => void
}

export function DiskList<D extends ListedDisk>({ disks, at, onOpen, ...list }: DiskListProps<D>) {
  const t = useT()
  const { shared, projects } = list
  const rows = disks.map((shown) => {
    const where = at(shown)
    return {
      ...list,
      ...where,
      shown,
      onOpen: () => onOpen(shown),
      key: `${where.project}/${shown.key}`,
    }
  })
  return (
    <>
      <TableContainer className="max-lg:hidden">
        <Table variant="ruled">
          <TableHeader>
            <TableRow>
              <TableHead>{t("data.name")}</TableHead>
              {projects ? <TableHead>{t("disk.cluster.project")}</TableHead> : null}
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
            {rows.map(({ key, ...row }) => (
              <DiskRow key={key} {...row} />
            ))}
          </TableBody>
        </Table>
      </TableContainer>
      <Card variant="list" className="lg:hidden">
        {rows.map(({ key, ...row }) => (
          <DiskItem key={key} {...row} />
        ))}
      </Card>
    </>
  )
}

type OneProps = DiskAt &
  Pick<DiskListProps, "nameOf" | "shared" | "projects"> & {
    shown: ListedDisk
    onOpen: () => void
  }

function DiskRow(props: OneProps) {
  const { shown, shared, projects, label } = props
  return (
    <TableRow>
      <TableCell>
        <span className="flex items-center gap-3">
          <DiskIcon shown={shown} />
          <span className="flex min-w-0 flex-col">
            <span className="flex items-center gap-2">
              <DiskName {...props} />
              <WithoutPod shown={shown} />
            </span>
            <WithoutPodSince shown={shown} />
            {shared ? null : <Second shown={shown} />}
          </span>
        </span>
      </TableCell>
      {projects ? (
        <TableCell>
          <span className="text-secondary">{label}</span>
        </TableCell>
      ) : null}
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
  const { shown, shared, label } = props
  const room = useRoom()(shown.disk)
  return (
    <GroupRow
      lead={shared ? undefined : <StatusDot health={room.health} className="shrink-0" />}
      title={
        <span className="flex items-center gap-2">
          <DiskName {...props} />
          <WithoutPod shown={shown} />
        </span>
      }
      sub={
        shared ? <SharedSub shown={shown} label={label} /> : <RoomSub shown={shown} label={label} />
      }
    >
      <DiskAction {...props} />
    </GroupRow>
  )
}

type SubProps = Pick<OneProps, "shown" | "label">

/** Under a name on a narrow screen, where one server has every disk. */
function SharedSub({ shown, label }: SubProps) {
  return (
    <span className="flex flex-col">
      <WithoutPodSince shown={shown} />
      {label ? <span>{label}</span> : null}
      <Second shown={shown} />
    </span>
  )
}

/** Under a name on a narrow screen: the room, then the project and the place. */
function RoomSub({ shown, label }: SubProps) {
  const t = useT()
  const room = useRoom()(shown.disk)
  const { place, unlimited } = shown.disk
  return (
    <span className="flex flex-col">
      <WithoutPodSince shown={shown} />
      <span>{room.room}</span>
      {unlimited && room.note ? <span>{room.note}</span> : null}
      {label ? (
        <>
          <span>
            {[label, place && placeWords(t, place)].filter(Boolean).join(t("common.sep"))}
          </span>
          <MissingCopies shown={shown} />
        </>
      ) : (
        <Place shown={shown} />
      )}
    </span>
  )
}

function DiskIcon({ shown }: { shown: ListedDisk }) {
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

const WithoutPod = ({ shown }: { shown: ListedDisk }) => {
  const t = useT()
  return withoutPod(shown) ? <Badge variant="secondary">{t("disk.withoutPod")}</Badge> : null
}

/** Under the name of a disk that no Pod uses: since when, if the cluster records it. */
function WithoutPodSince({ shown }: { shown: ListedDisk }) {
  const { t, locale } = useI18n()
  if (shown.kind !== "other" || !withoutPod(shown) || !shown.unusedSince) return null
  return (
    <span className="type-meta text-secondary">
      {t("disk.withoutPodSince", formatDate(shown.unusedSince, locale))}
    </span>
  )
}

/** Under the name: the folder a service keeps on it, or the claims of a database. */
function Second({ shown }: { shown: ListedDisk }) {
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

function Room({ shown }: { shown: ListedDisk }) {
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

function Place({ shown: { disk } }: { shown: ListedDisk }) {
  const t = useT()
  if (!disk.place) return <span>—</span>
  return (
    <span className="flex flex-col text-secondary">
      <span>{placeWords(t, disk.place)}</span>
      <MissingCopies shown={{ disk }} />
    </span>
  )
}

function MissingCopies({ shown: { disk } }: { shown: Pick<ListedDisk, "disk"> }) {
  const t = useT()
  const missing = disk.place ? missingCopies(t, disk.place) : undefined
  return missing ? <span className="text-warn-strong">{missing}</span> : null
}

/** The rows of several projects do not say what a person may change: opening one reads it. */
function DiskAction(props: OneProps) {
  const t = useT()
  if (props.component) return null
  return props.projects ? (
    <OpenDisk {...props} word={t("common.view")} />
  ) : (
    <ProjectAction {...props} />
  )
}

function ProjectAction(props: OneProps) {
  const t = useT()
  const { project, shown } = props
  const mayChange = useGate(project, "changeServices").open
  if (shown.kind === "other" && shown.removable && mayChange)
    return <RemoveDisk project={project} claim={shown.key} uid={shown.disk.uid} />
  const edits = mayChange && shown.kind === "service" && shown.users[0]?.kind !== "Job"
  return <OpenDisk {...props} word={edits ? t("common.edit") : t("common.view")} />
}

function OpenDisk({ shown, nameOf, onOpen, word }: OneProps & { word: string }) {
  return (
    <Button variant="ghost" size="sm" aria-label={`${word} ${nameOf(shown)}`} onClick={onOpen}>
      {word}
    </Button>
  )
}

function RemoveDisk({ project, claim, uid }: { project: string; claim: string; uid?: string }) {
  const t = useT()
  const deletion = useDiskDeletion(project, { name: claim, uid }, { type: "root" })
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
