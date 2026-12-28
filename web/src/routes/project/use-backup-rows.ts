import { useQuery } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { projectVolumeRestoresQuery } from "@/api/queries"
import { useBackups } from "@/components/backups"
import { mergeErrors } from "@/lib/status"
import { backupRows, mayHaveStored, withStored } from "@/model/project-backups"
import type { Project } from "@/model/service"
import { startable } from "@/routes/database/backups"
import { useProjectDisks } from "@/routes/project/use-project-disks"

/** A row for each database and disk of the project, with what of it could not be read. */
export function useBackupRows(project: string, data: Project, unreadable: Schemas.Status[]) {
  const disks = useProjectDisks(project, data, unreadable)
  const backups = useBackups(project)
  const read = shownData(backups)
  const rows = backupRows({
    data: read,
    databases: disks.databases,
    disks: disks.disks,
    startable,
  })
  const claims = rows.flatMap((row) => (row.kind === "disk" && !row.uninstalled ? [row.claim] : []))
  const stored = useQuery(
    projectVolumeRestoresQuery(project, disks.pending || backups.isPending ? [] : claims),
  )
  const restores = shownData(stored)
  const storedOf = (claim: string) =>
    restores?.get(claim) ?? (stored.isPending ? "reading" : "unread")
  const complete = disks.complete && !isUnread(backups) && (read?.errors.length ?? 0) === 0
  return {
    databases: disks.databases,
    restores,
    stored,
    rows: rows.map((row) => (mayHaveStored(row) ? withStored(row, storedOf(row.claim)) : row)),
    data: read,
    pending: disks.pending || backups.isPending,
    complete,
    errors: mergeErrors(disks.refusals, read?.errors ?? []),
    error: unreadWhy(backups) ?? disks.error ?? unreadWhy(stored),
  }
}
