// One disk of the cluster's list, opened. The list has what it shows and no more, so the disk's
// project is read now: a change needs its services, and what the person may change there.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { namespaceQuery, projectQuery } from "@/api/queries/projects"
import { useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import type { ClusterDisk } from "@/model/cluster-disks"
import { withoutDatabases } from "@/model/database-parts"
import type { Project } from "@/model/service"
import { OpenedDisk } from "@/components/disks/opened"
import { useProjectDisks } from "@/components/disks/use-project-disks"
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
  if (view.isPending || rights.isPending) return <Waiting {...props} />
  if (isUnread(view))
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
  const disk = read.disks.find(({ key }) => key === shown.key)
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
      services={data.services}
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
