import { useState } from "react"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { useBackups } from "@/components/backups"
import { useDiskBackup } from "@/components/disks/backup"
import { toastRefusal, usePlanner } from "@/components/plan/planner"
import { ScheduleDrawer } from "@/components/volume-backups"
import { useI18n } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { lastBackupOf, type BackupUser } from "@/model/volume-backups"

/** The service that uses the disk. */
export interface DiskUser {
  workload: Schemas.WorkloadRef
  container?: string
  mountPath: string
}

/** Deletes one disk: the plan says what happens to its files and to the service, offers a backup
 * when there is none, and waits for a tick. `as` is who its backups run as. */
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
  const backUpNow = () =>
    void zeabur
      .planVolumeBackupNow(project, name)
      .then(({ changes }) => planner.reopen({ title: t("backups.volume.planNow", name), changes }))
      .catch(toastRefusal(t, locale))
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
  const last = lastBackupOf(useBackups(project).data, name)
  const lastBackup =
    last.at === undefined
      ? t(`disk.delete.${last.said}`)
      : t(`disk.delete.${last.said}`, formatDayTime(last.at, locale))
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
          lastBackup,
        ],
        action: t("disk.delete"),
      },
      tick: (kept) => t("disk.delete.understood", name, kept),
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
