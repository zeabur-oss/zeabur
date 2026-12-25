import { useQuery } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import { useBackups } from "@/components/backups"
import { backupRows } from "@/model/project-backups"
import type { Project } from "@/model/service"
import { startable } from "@/routes/database/backups"
import { useProjectDisks } from "@/routes/project/use-project-disks"

/** A row for each database and disk of the project, with what of it could not be read. */
export function useBackupRows(project: string, data: Project, unreadable: Schemas.Status[]) {
  const disks = useProjectDisks(project, data, unreadable)
  const databases = useQuery(databasesQuery(project))
  const backups = useBackups(project)
  const read = shownData(backups)
  const rows = backupRows({
    data: read,
    databases: shownData(databases)?.items ?? [],
    disks: disks.disks,
    startable,
  })
  const complete = disks.complete && !isUnread(backups) && (read?.errors.length ?? 0) === 0
  return {
    rows,
    data: read,
    pending: disks.pending || backups.isPending,
    complete,
    error: unreadWhy(backups) ?? disks.error,
  }
}
