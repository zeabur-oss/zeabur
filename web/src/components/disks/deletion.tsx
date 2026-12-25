import { useState } from "react"
import { toast } from "sonner"

import { toProblem, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { useDiskBackup } from "@/components/disks/backup"
import { usePlanner } from "@/components/plan/planner"
import { ScheduleDrawer } from "@/components/volume-backups"
import { useI18n } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { problemText } from "@/model/problem"
import { type BackupUser } from "@/model/volume-backups"

/** The service that uses the disk. */
export interface DiskUser {
  workload: Schemas.WorkloadRef
  container?: string
  mountPath: string
}

/** Deletes one disk: the plan says what happens to its files and to the service, offers a backup
 * when there is none, and waits for a tick. `as` is who its backups run as. */
export function useDiskDeletion(project: string, claim: string, as: BackupUser, user?: DiskUser) {
  const { t, locale } = useI18n()
  const planner = usePlanner(project, undefined, true)
  const backup = useDiskBackup(project, [claim])
  const [settingUp, setSettingUp] = useState(false)
  const backUpNow = () =>
    void zeabur
      .planVolumeBackupNow(project, claim)
      .then(({ changes }) => planner.reopen({ title: t("backups.volume.planNow", claim), changes }))
      .catch((error: unknown) => {
        const text = problemText(t, locale, toProblem(error))
        toast.error(text.headline, { description: text.why ?? text.fix })
      })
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
  const restorable = !backup
    ? t("disk.delete.backupUnknown")
    : backup.latest
      ? t("disk.delete.restorable", formatDayTime(backup.latest, locale))
      : t("disk.delete.noBackup")
  const start = () =>
    planner.plan({
      title: t("disk.delete.title", claim),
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
          name: claim,
        },
      ],
      summary: {
        lines: [
          user
            ? t("disk.delete.unused", user.workload.name, user.mountPath)
            : t("disk.delete.withoutPod"),
          restorable,
        ],
        action: t("disk.delete"),
      },
      tick: (kept) => t("disk.delete.understood", claim, kept),
      first: backup?.offer && first[backup.offer],
    })
  const dialog = (
    <>
      {planner.dialog}
      {settingUp ? (
        <ScheduleDrawer
          project={project}
          claim={claim}
          user={as}
          onClose={() => setSettingUp(false)}
        />
      ) : null}
    </>
  )
  return { start, dialog }
}
