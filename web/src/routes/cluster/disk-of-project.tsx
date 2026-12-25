// One disk of the cluster's list, opened. The list has what it shows and no more, so the disk's
// project is read now: a change needs its services, and what the person may change there.
import { useQuery } from "@tanstack/react-query"
import { useEffect, useEffectEvent, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { namespaceQuery, projectQuery } from "@/api/queries"
import { useBackups } from "@/components/backups"
import { useDiskDeletion } from "@/components/disks/deletion"
import { useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { PlanDialogPending } from "@/components/plan/pending"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { sameDisk, type ClusterDisk } from "@/model/cluster-disks"
import { withoutDatabases } from "@/model/database-parts"
import type { Project } from "@/model/service"
import { OpenedDisk } from "@/routes/project/disk-opened"
import { useProjectDisks } from "@/routes/project/use-project-disks"
import { Button } from "@zeabur-oss/design-system/components/button"

interface Props {
  shown: ClusterDisk
  name: string
  /** Stays mounted when closed: the dialog that deletes a disk opens in the drawer's place. */
  open: boolean
  onClose: () => void
}

export function DiskOfProject(props: Props) {
  const { shown } = props
  const view = useQuery(projectQuery(shown.project))
  const rights = useQuery(namespaceQuery(shown.project))
  const mayChange = useGate(shown.project, "changeServices").open
  const removes = shown.kind === "unused" && mayChange
  if (removes && !rights.isPending) return <DeleteDisk {...props} />
  if (view.isPending || rights.isPending) return <Waiting {...props} />
  if (!view.data)
    return (
      <Waiting {...props}>
        <Problem error={view.error} />
      </Waiting>
    )
  return (
    <ReadDisk
      {...props}
      data={withoutDatabases(view.data)}
      unreadable={view.data.errors}
      mayChange={mayChange}
    />
  )
}

function ReadDisk({
  data,
  unreadable,
  mayChange,
  ...props
}: Props & { data: Project; unreadable: Schemas.Status[]; mayChange: boolean }) {
  const t = useT()
  const { shown, open, onClose } = props
  const read = useProjectDisks(shown.project, data, unreadable)
  if (read.pending) return <Waiting {...props} />
  const disk = sameDisk(read.disks, shown)
  if (!disk)
    return (
      <Waiting {...props}>
        {read.error ? (
          <Problem error={read.error} />
        ) : (
          <p className="type-body text-secondary">{t("disk.gone")}</p>
        )}
      </Waiting>
    )
  return (
    <OpenedDisk
      shown={disk}
      project={shown.project}
      storage={read.storage}
      missing={read.missing}
      mayChange={mayChange}
      open={open}
      onClose={onClose}
    />
  )
}

/** The drawer while there is no disk to show in it: it loads, or says why. */
function Waiting({ name, open, onClose, children }: Props & { children?: ReactNode }) {
  const t = useT()
  if (!open) return null
  return (
    <FormDrawer
      title={name}
      onClose={onClose}
      footer={
        <div className="flex justify-end">
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("common.close")}
          </Button>
        </div>
      }
    >
      {children ?? <LoadingRows label={t("common.loading")} rows={4} />}
    </FormDrawer>
  )
}

/** Plans the deletion as soon as the disk's backups are known: the plan says if there is one. */
function DeleteDisk({ shown, name, open, onClose }: Props) {
  const t = useT()
  const backups = useBackups(shown.project)
  const deletion = useDiskDeletion(shown.project, name, { type: "root" })
  const start = useEffectEvent(() => {
    onClose()
    deletion.start()
  })
  const ready = open && !backups.isPending
  useEffect(() => {
    if (ready) start()
  }, [ready])
  return (
    <>
      {open ? <PlanDialogPending title={t("disk.delete.title", name)} onClose={onClose} /> : null}
      {deletion.dialog}
    </>
  )
}
