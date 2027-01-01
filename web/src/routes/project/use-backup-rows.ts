import { useQuery } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { databaseBackupsQuery } from "@/api/queries/databases"
import { projectVolumeRestoresQuery } from "@/api/queries/backups"
import { useBackups } from "@/components/backups"
import { mergeErrors } from "@/lib/status"
import { backupRows, mayHaveStored, withStored } from "@/model/project-backups"
import type { Project } from "@/model/service"
import { startable } from "@/components/database-backup/now"
import { useProjectDisks } from "@/components/disks/use-project-disks"

/** A row for each database and disk of the project, with what of it could not be read. */
export function useBackupRows(project: string, data: Project, unreadable: Schemas.Status[]) {
  const disks = useProjectDisks(project, data, unreadable)
  const backups = useBackups(project)
  const detailed = useQuery(databaseBackupsQuery(project))
  const databases = shownData(detailed)?.items ?? []
  const read = shownData(backups)
  const pending = disks.pending || backups.isPending || detailed.isPending
  const rows = backupRows({
    data: read,
    databases,
    disks: disks.disks,
    startable,
  })
  const claims = rows.flatMap((row) => (row.kind === "disk" && !row.uninstalled ? [row.claim] : []))
  const stored = useQuery(projectVolumeRestoresQuery(project, pending ? [] : claims))
  const restores = shownData(stored)
  const storedOf = (claim: string) =>
    restores?.get(claim) ?? (stored.isPending ? "reading" : "unread")
  const complete =
    disks.complete && !isUnread(backups) && !isUnread(detailed) && (read?.errors.length ?? 0) === 0
  return {
    databases,
    restores,
    stored,
    rows: rows.map((row) => (mayHaveStored(row) ? withStored(row, storedOf(row.claim)) : row)),
    data: read,
    pending,
    complete,
    errors: mergeErrors(disks.refusals, [
      ...(shownData(detailed)?.errors ?? []),
      ...(read?.errors ?? []),
    ]),
    error: unreadWhy(backups) ?? unreadWhy(detailed) ?? disks.error ?? unreadWhy(stored),
  }
}
