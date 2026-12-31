// Changing one disk of a service.
import type { Schemas } from "@/api/client"
import { useDiskDeletion } from "@/components/disks/deletion"
import { DiskEdit } from "@/components/disks/drawer"
import type { Disk } from "@/model/disk"
import { claimOf, type Service } from "@/model/service"
import type { ProjectStorage } from "@/model/storage"
import { backupUser } from "@/model/volume-backups"
import { problemsOf, type VolumeProblem, type VolumeRow } from "@/model/volume-edit"
import type { MissingReason } from "@/model/volume-use"

type Mount = Schemas.Mount

export interface DiskRowProps {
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

/** What is wrong with a disk as typed, beside the service's other disks and mounts. */
export function diskProblem(service: Service, disks: readonly VolumeRow[], typed: VolumeRow) {
  const container = typed.container ?? service.containers.find((c) => !c.init)?.name
  const taken = otherMounts(service)
    .filter((other) => other.container === container)
    .map(({ mount }) => ({ container: typed.container, mountPath: mount.mountPath }))
  return problemsOf([...disks.filter((r) => r.id !== typed.id), typed], taken).get(typed.id)
}

export const otherMounts = (service: Service) =>
  service.containers.flatMap((c) =>
    c.mounts
      .filter((m) => m.kind !== "PersistentVolumeClaim")
      .map((mount) => ({ container: c.name, mount })),
  )

/** A Job's template cannot change; a StatefulSet's disks come from its claim templates. */
export const rightsOver = ({ kind }: Service) => ({
  editable: kind !== "Job",
  addable: kind !== "Job" && kind !== "StatefulSet",
})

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
