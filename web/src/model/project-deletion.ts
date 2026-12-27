// What deleting a project takes and what holds a project being deleted, in the terms the plan
// preview and the project page show them.
import type { Schemas } from "@/api/client"
import { engineName } from "@/model/databases"

type Run = Schemas.BackupRun

/** A backup this recent does not call for another before the project goes. */
const RECENT_MS = 24 * 60 * 60 * 1000

/** What happens to a volume's data: `Retain` keeps the PersistentVolume, `Delete` deletes it and
 * `Recycle` its files. Unknown when the PersistentVolume could not be read; a claim that was never
 * bound has none. */
export type DataFate = "deleted" | "kept" | "unknown"

export function dataFate(volume: Schemas.VolumeDeletion): DataFate | undefined {
  if (!volume.volume) return undefined
  switch (volume.reclaimPolicy) {
    case "Delete":
    case "Recycle":
      return "deleted"
    case "Retain":
      return "kept"
    default:
      return "unknown"
  }
}

/** The volumes of each fate, the lost ones first. */
export const volumeFates = (volumes: readonly Schemas.VolumeDeletion[]) =>
  (["deleted", "kept", "unknown"] as const)
    .map((fate) => ({
      fate,
      claims: volumes.filter((v) => dataFate(v) === fate).map((v) => v.claim),
    }))
    .filter(({ claims }) => claims.length > 0)

/** Whether `run` is a backup that succeeded within the last day. */
export function recentBackup(run: Run | null | undefined, now = Date.now()): boolean {
  if (!run || run.outcome !== "succeeded" || !run.finishedAt) return false
  const finished = new Date(run.finishedAt).getTime()
  return !Number.isNaN(finished) && now - finished < RECENT_MS
}

type Backup = Schemas.BackupDeletion

/** The project's backups that go with it, by what keeps them, those kept where the server
 * could not tell, and those that stay. */
export function backupFates(backups: Backup[]): {
  going: { keptIn: string; backups: Backup[] }[]
  unknown: Backup[]
  staying: Backup[]
} {
  const going: { keptIn: string; backups: Backup[] }[] = []
  for (const backup of backups) {
    if (backup.fate !== "goes" || !backup.keptIn) continue
    const group = going.find((g) => g.keptIn === backup.keptIn)
    if (group) group.backups.push(backup)
    else going.push({ keptIn: backup.keptIn, backups: [backup] })
  }
  return {
    going,
    unknown: backups.filter((b) => b.fate === "unknown"),
    staying: backups.filter((b) => b.fate === "stays"),
  }
}

/** How the project's data comes back after the deletion: with Velero's "Restore deleted project"
 * when the cluster holds a Velero backup of the project, else from each database's or volume's
 * own S3 backup that stays. */
export function restoreAfterDeletion(backups: Backup[]): "project" | "s3" | undefined {
  if (backups.some((b) => b.kind === "project")) return "project"
  if (backups.some((b) => b.fate === "stays")) return "s3"
  return undefined
}

/** When the newest cluster backup of the project that left nothing out ended. */
export const lastClusterBackup = (backups?: Pick<Schemas.ProjectBackups, "coverage">) =>
  backups?.coverage.find((c) => c.target.kind === "namespace")?.restorableTo ?? undefined

/** The deletion warning of a plan, when it deletes the project. */
export function projectDeletionOf(
  warnings: Schemas.PlanWarning[],
): Extract<Schemas.PlanWarning, { type: "deletesProject" }> | undefined {
  for (const warning of warnings) {
    if (warning.type === "deletesProject") return warning
  }
  return undefined
}

/** What a held object is called: CloudNativePG's kind for a PostgreSQL database is `Cluster`, which
 * reads as the Kubernetes cluster. Other kinds name themselves. */
export const heldKind = (held: Pick<Schemas.HeldObject, "group" | "kind">) =>
  held.group === "postgresql.cnpg.io" && held.kind === "Cluster"
    ? engineName("postgresql")
    : held.kind
