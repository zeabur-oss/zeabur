// The disks of a service, one row each, and the way to add one.
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { useDiskDeletion } from "@/components/disks/deletion"
import { missingCopies, placeWords, useRoom } from "@/components/disks/words"
import { useHold, type SaidEdit } from "@/components/plan/draft"
import { SettingButton, SettingRow, useReadOnly } from "@/components/setting-rows"
import { StatusPill } from "@/components/status"
import { useStorage } from "@/components/storage-class"
import { VolumeBackups } from "@/components/volume-backups"
import { useVolumeFills, VolumeUseMissing } from "@/components/volume-use"
import { useT, type Translate } from "@/i18n"
import { createdKey, entrance } from "@/lib/created"
import { plainAmount } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import { diskOf, onlyServer, smallerClaims, type Disk } from "@/model/disk"
import { claimOf, type Service } from "@/model/service"
import type { ProjectStorage } from "@/model/storage"
import { backupUser } from "@/model/volume-backups"
import {
  changesOf,
  problemsOf,
  rowId,
  rowOf,
  rowState,
  type VolumeProblem,
  type VolumeRow,
} from "@/model/volume-edit"
import { claimMounts, type MissingReason } from "@/model/volume-use"
import { DiskEdit, DiskView } from "@/routes/service/disk-drawer"
import { NewDiskDrawer } from "@/routes/service/new-disk"
import { Button } from "@zeabur-oss/design-system/components/button"

type Mount = Schemas.Mount

/** What is wrong with a disk as typed, beside the service's other disks and mounts. */
export function diskProblem(service: Service, disks: readonly VolumeRow[], typed: VolumeRow) {
  const container = typed.container ?? service.containers.find((c) => !c.init)?.name
  const taken = otherMounts(service)
    .filter((other) => other.container === container)
    .map(({ mount }) => ({ container: typed.container, mountPath: mount.mountPath }))
  return problemsOf([...disks.filter((r) => r.id !== typed.id), typed], taken).get(typed.id)
}

/** The disks with their edits, which wait in the draft. */
function useDiskEdits(
  service: Service,
  mounts: ReturnType<typeof claimMounts>,
  multi: boolean,
  storage: ProjectStorage | undefined,
) {
  const t = useT()
  const readOnly = useReadOnly()
  const workload = { kind: service.kind, name: service.name }
  // Changed disks only; the rest follow the cluster.
  const [all, setEdits] = useState<VolumeRow[]>([])
  const live = mounts.map(({ container, mount }) => ({
    mount,
    now: rowOf(container, mount, multi),
  }))
  // The edit of a disk that is gone goes with it.
  const mounted = new Set(live.map(({ now }) => now.id))
  const edits = all.filter((row) => mounted.has(row.id))
  const save = (row: VolumeRow) =>
    setEdits((all) => [
      ...all.filter((r) => r.id !== row.id),
      ...(rowState(row) === "same" ? [] : [row]),
    ])
  const undo = (row: VolumeRow) => setEdits((all) => all.filter((r) => r.id !== row.id))
  const rows = live.map(({ mount, now }) => ({
    mount,
    row: edits.find((r) => r.id === now.id) ?? now,
  }))
  const taken = service.containers.flatMap((c) =>
    c.mounts.map((m) => ({
      container: multi || c.init ? c.name : undefined,
      mountPath: m.mountPath,
      name: m.name,
    })),
  )
  const problemOf = (typed: VolumeRow) =>
    diskProblem(
      service,
      rows.map((r) => r.row),
      typed,
    )
  /** The same for a new disk, which is there before the draft is applied. */
  const newProblemOf = (typed: VolumeRow) =>
    problemsOf([typed], [...taken, ...rows.map(({ row }) => row)]).get(typed.id)
  const claimsBehind = (claim: string) => {
    const mount = mounts.find((m) => claimOf(m.mount) === claim)?.mount
    return mount ? diskOf(storage, service, mount).claims : [claim]
  }
  const changes = readOnly
    ? []
    : changesOf(edits, workload, (claim, size) => smallerClaims(storage, claimsBehind(claim), size))
  const problems = edits.filter(problemOf)
  useHold(
    "storage",
    changes.length > 0
      ? {
          changes,
          said: edits.map((row) => diskSaid(t, row)),
          blocked: problems.length > 0 ? t("storage.blocked", problems.length) : undefined,
          scope: { ops: ["expandVolume", "editMount", "removeVolume"], workload },
          applied: () => setEdits((now) => now.filter((row) => !edits.includes(row))),
        }
      : undefined,
  )
  return { rows, problemOf, newProblemOf, save, undo }
}

const pathOf = ({ row }: { row: VolumeRow }) => row.mountPath.trim()

/** The service's disks, each opened in a drawer, and the way to add one. */
export function StorageRows({ project, service }: { project: string; service: Service }) {
  const mounts = claimMounts(service)
  const storage = useStorage(project)
  const volumes = useVolumeFills(
    project,
    service,
    mounts.map(({ mount }) => mount),
  )
  const containers = service.containers.filter((c) => !c.init)
  const multi = containers.length > 1
  const { editable, addable } = rightsOver(service)
  const { rows, problemOf, newProblemOf, save, undo } = useDiskEdits(
    service,
    mounts,
    multi,
    storage,
  )
  const disks = rows.map(({ mount, row }) => ({
    mount,
    row,
    disk: diskOf(storage, service, mount, volumes.fill(mount)),
  }))
  const unmeasured = disks.some(({ disk }) => !disk.fill && !disk.unlimited)
  return (
    <>
      {disks.map((shown) => (
        <DiskRow
          key={shown.row.id}
          {...shown}
          project={project}
          service={service}
          storage={storage}
          missing={volumes.missing}
          problemOf={problemOf}
          editable={editable}
          removable={addable}
          onSave={save}
          onUndo={() => undo(shown.row)}
        />
      ))}
      {volumes.missing && unmeasured ? (
        <div className="px-5 py-3">
          <VolumeUseMissing reason={volumes.missing} />
        </div>
      ) : null}
      <AddDiskRow
        project={project}
        service={service}
        some={mounts.length > 0}
        storage={storage}
        containers={multi ? containers : undefined}
        problemOf={newProblemOf}
      />
      <OtherMounts service={service} />
    </>
  )
}

/** A Job's template cannot change; a StatefulSet's disks come from its claim templates. */
export const rightsOver = ({ kind }: Service) => ({
  editable: kind !== "Job",
  addable: kind !== "Job" && kind !== "StatefulSet",
})

/** The last row: what a service without a disk loses, and the way to add one. */
function AddDiskRow({
  project,
  service,
  some,
  storage,
  containers,
  problemOf,
}: {
  project: string
  service: Service
  some: boolean
  storage: ProjectStorage | undefined
  containers?: readonly { name: string }[]
  problemOf: (row: VolumeRow) => VolumeProblem | undefined
}) {
  const t = useT()
  const [adding, setAdding] = useState(false)
  const { editable, addable } = rightsOver(service)
  const fixed = editable ? "form.statefulVolumes" : "storage.emptyJob"
  return (
    <SettingRow
      label={t(some ? "disk.more" : "disk.title")}
      hint={t(!addable ? fixed : some ? "disk.moreHint" : "storage.none")}
    >
      {addable ? (
        <SettingButton onClick={() => setAdding(true)}>{t("disk.add")}</SettingButton>
      ) : null}
      {adding ? (
        <NewDiskDrawer
          project={project}
          service={service}
          storage={storage}
          containers={containers}
          problemOf={problemOf}
          onClose={() => setAdding(false)}
        />
      ) : null}
    </SettingRow>
  )
}

/** The backups of the service's volumes, a section of their own. */
export function StorageBackups({ project, service }: { project: string; service: Service }) {
  const mounts = claimMounts(service).map(({ mount }) => mount)
  return (
    <VolumeBackups
      project={project}
      service={service}
      claims={mounts.map(claimOf)}
      mounts={Object.fromEntries(mounts.map((mount) => [claimOf(mount), mount]))}
    />
  )
}

const otherMounts = (service: Service) =>
  service.containers.flatMap((c) =>
    c.mounts
      .filter((m) => m.kind !== "PersistentVolumeClaim")
      .map((mount) => ({ container: c.name, mount })),
  )

/** Files that do not come from a volume of the service's own: its config files, Secrets and scratch space. */
function OtherMounts({ service }: { service: Service }) {
  const t = useT()
  const other = otherMounts(service)
  if (other.length === 0) return null
  return (
    <SettingRow
      label={t("storage.otherMounts")}
      hint={
        <span className="flex flex-col gap-1 pt-1">
          {other.map(({ container, mount }) => (
            <span key={rowId(container, mount.mountPath)} className="flex flex-wrap gap-x-2">
              <span className="type-mono text-main" translate="no">
                {mount.mountPath}
              </span>
              {mountWords(t, mount)}
            </span>
          ))}
        </span>
      }
    />
  )
}

/** What an edit changes on a disk, as `before → after`. */
function changedParts(t: Translate, row: VolumeRow): string {
  const { was } = row
  if (!was) return ""
  const mountPath = row.mountPath.trim()
  const size = (value: string) => plainAmount(t, value, "bytes")
  return t(
    "common.list",
    [
      mountPath !== was.mountPath &&
        t("draft.fromTo", t("storage.mountPath"), was.mountPath, mountPath),
      row.size.trim() !== was.size &&
        t("draft.fromTo", t("disk.size"), size(was.size), size(row.size)),
      row.readOnly !== was.readOnly &&
        (row.readOnly ? t("storage.readOnly") : t("storage.writable")),
    ].filter((part) => part !== false),
  )
}

/** A disk's edit in a few words, for the bar that holds it. */
const diskSaid = (t: Translate, row: VolumeRow): SaidEdit => {
  const path = row.was?.mountPath ?? row.mountPath
  return row.removed
    ? { name: t("storage.said.removed", path) }
    : { name: t("storage.said.changed", path), value: changedParts(t, row) }
}

interface DiskRowProps {
  project: string
  service: Service
  storage: ProjectStorage | undefined
  row: VolumeRow
  /** As in the cluster. */
  mount: Mount
  disk: Disk
  missing?: MissingReason
  problemOf: (row: VolumeRow) => VolumeProblem | undefined
  editable: boolean
  removable: boolean
  onSave: (row: VolumeRow) => void
  onUndo: () => void
}

function DiskRow(props: DiskRowProps) {
  const t = useT()
  const { service, row, mount, editable, onUndo } = props
  const [open, setOpen] = useState<"edit" | "view">()
  // An undo of another disk can take back the path this one was given.
  const problem = rowState(row) === "same" ? undefined : props.problemOf(row)
  const path = pathOf(props)
  const button = (what: "edit" | "view") => (
    <SettingButton label={`${t(`common.${what}`)} ${path}`} onClick={() => setOpen(what)}>
      {t(`common.${what}`)}
    </SettingButton>
  )
  const fresh = createdKey.volume({ kind: service.kind, name: service.name }, mount.mountPath)
  return (
    <SettingRow
      label={
        <span
          className={cn("type-mono wrap-anywhere", row.removed && "line-through", entrance(fresh))}
          translate="no"
        >
          {path}
        </span>
      }
      container={row.container}
      hint={<DiskLines row={row} mount={mount} disk={props.disk} />}
      error={problem && t(`storage.problem.${problem}`)}
      value={
        <>
          {button("view")}
          {open === "view" ? <DiskView {...props} onClose={() => setOpen(undefined)} /> : null}
        </>
      }
    >
      {row.removed ? (
        <Button variant="ghost" size="sm" onClick={onUndo}>
          {t("vars.undo")}
        </Button>
      ) : (
        button(editable ? "edit" : "view")
      )}
      {open === "view" ? <DiskView {...props} onClose={() => setOpen(undefined)} /> : null}
      <ChangeDisk {...props} open={open === "edit"} onClose={() => setOpen(undefined)} />
    </SettingRow>
  )
}

/** The drawer that changes a disk, and the dialog that deletes it, which opens in its place. */
export function ChangeDisk({
  open,
  onClose,
  ...props
}: Omit<DiskRowProps, "onUndo"> & {
  open: boolean
  onClose: () => void
  saveLabel?: string
  onBackups?: () => void
}) {
  const { project, service, row, mount, disk, removable, onSave } = props
  const deletion = useDiskDeletion(
    project,
    { name: claimOf(mount), uid: disk.uid },
    backupUser(service),
    {
      workload: { kind: service.kind, name: service.name },
      container: row.container,
      mountPath: mount.mountPath,
    },
  )
  const leave = (then: () => void) => () => {
    onClose()
    then()
  }
  return (
    <>
      {open ? (
        <DiskEdit
          {...props}
          onUnmount={removable ? leave(() => onSave({ ...row, removed: true })) : undefined}
          // A claim that is not there has nothing to delete.
          onDelete={removable && mount.size ? leave(deletion.start) : undefined}
          onClose={onClose}
        />
      ) : null}
      {deletion.dialog}
    </>
  )
}

const stateWord = {
  changed: "text-warn-strong",
  removed: "text-fail-strong",
} as const

/** What the draft does to a disk. */
function DraftLine({ row }: { row: VolumeRow }) {
  const t = useT()
  const state = rowState(row)
  if (state !== "changed" && state !== "removed") return null
  return (
    <span className={stateWord[state]}>
      {state === "removed" ? t("storage.unmounts") : t("disk.changed", changedParts(t, row))}
    </span>
  )
}

/** Where a disk's data is and its missing copies. An unlimited disk already names the server
 * whose room it shares. */
function placeLines(t: Translate, { place, unlimited }: Disk) {
  if (!place) return {}
  const named = unlimited && onlyServer(place) !== undefined
  return { where: named ? undefined : placeWords(t, place), missing: missingCopies(t, place) }
}

/** Under a disk's path: what the draft does to it, its room, where its data is, and what is wrong. */
function DiskLines({ row, mount, disk }: { row: VolumeRow; mount: Mount; disk: Disk }) {
  const t = useT()
  const { room, health, note } = useRoom()(disk)
  const { where, missing } = placeLines(t, disk)
  const about = [room, where, row.readOnly ? t("storage.readOnly") : undefined].filter(
    (part) => part !== undefined,
  )
  return (
    <span className="flex min-w-0 flex-col gap-1">
      <DraftLine row={row} />
      <span>{t("disk.about", about)}</span>
      {mount.status && mount.status !== "Bound" ? (
        <StatusPill health="warn" size="sm">
          {phaseWord(mount.status, t)}
        </StatusPill>
      ) : null}
      {missing ? <span className="text-warn-strong">{missing}</span> : null}
      {note ? (
        <span className={health === "fail" ? "text-fail-strong" : "text-warn-strong"}>{note}</span>
      ) : null}
    </span>
  )
}

function phaseWord(phase: string, t: Translate): string {
  if (phase === "Pending") return t("storage.pending")
  if (phase === "Lost") return t("storage.lost")
  return phase
}

function mountWords(t: Translate, mount: Mount): string {
  const name = mount.object?.name ?? mount.name
  switch (mount.kind) {
    case "ConfigMap":
      return t("storage.fromConfig", name)
    case "Secret":
      return t("storage.fromSecret", name)
    case "EmptyDir":
    case "Ephemeral":
      return t("storage.scratch")
    case "DownwardAPI":
    case "Projected":
      return t("storage.fromCluster")
    default:
      return mount.name
  }
}
