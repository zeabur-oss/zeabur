import { useState } from "react"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { useDiskBackup } from "@/components/disks/backup"
import { toastRefusal, usePlanner } from "@/components/plan/planner"
import { ScheduleDrawer } from "@/components/volume-backups"
import { useI18n } from "@/i18n"
import type { BackupUser } from "@/model/volume-backups"

/** The service that uses the disk. */
export interface DiskUser {
  workload: Schemas.WorkloadRef
  container?: string
  mountPath: string
}

/** Deletes one disk: the plan says what happens to its files and to the service, offers a backup
 * first, and waits for its name. `as` is who its backups run as. */
export function useDiskDeletion(
  project: string,
  claim: { name: string; uid?: string },
  as: BackupUser,
  user?: DiskUser,
) {
  const { name, uid } = claim
  const { t, locale } = useI18n()
  const planner = usePlanner(project, undefined, true)
  const backup = useDiskBackup(project, [name])
  const [settingUp, setSettingUp] = useState(false)
  const backUpNow = () => {
    planner.close()
    void zeabur
      .planVolumeBackupNow(project, name)
      .then(({ changes }) => planner.plan({ title: t("backups.volume.planNow", name), changes }))
      .catch(toastRefusal(t, locale))
  }
  const first = {
    now: { label: t("disk.delete.backUpFirst"), onClick: backUpNow },
    setUp: {
      label: t("disk.delete.backUpFirst"),
      onClick: () => {
        planner.close()
        setSettingUp(true)
      },
    },
  }
  const start = () =>
    planner.plan({
      title: t("disk.delete.title", name),
      service: user?.workload,
      changes: [
        ...(user
          ? [
              {
                op: "removeVolume" as const,
                workload: user.workload,
                container: user.container,
                mountPath: user.mountPath,
              },
            ]
          : []),
        {
          op: "delete",
          resource: { group: "", version: "v1", resource: "persistentvolumeclaims" },
          name,
          uid,
        },
      ],
      summary: {
        lines: [
          user
            ? t("disk.delete.unused", user.workload.name, user.mountPath)
            : t("disk.delete.withoutPod"),
        ],
        action: t("disk.delete"),
      },
      first: backup?.offer && first[backup.offer],
    })
  const dialog = (
    <>
      {planner.dialog}
      {settingUp ? (
        <ScheduleDrawer
          project={project}
          claim={name}
          user={as}
          onClose={() => setSettingUp(false)}
        />
      ) : null}
    </>
  )
  return { start, dialog }
}
