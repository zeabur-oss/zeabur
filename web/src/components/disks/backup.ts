import { useBackups } from "@/components/backups"
import { useGate } from "@/components/gate"
import type { Schemas } from "@/api/client"
import { k8upState, labelable, scheduleOf } from "@/model/volume-backups"

export interface DiskBackup {
  /** When the newest backup that succeeded ended; absent when there is none. */
  latest?: string
  /** What the person can do about a disk without one: start the schedule's backup now, or set a
   * schedule up. */
  offer?: "now" | "setUp"
}

const endOf = (run: Schemas.BackupRun) => run.finishedAt ?? run.startedAt ?? undefined

/** The backups of the disks behind `claims`; `undefined` while they are not known. */
export function useDiskBackup(project: string, claims: readonly string[]): DiskBackup | undefined {
  const gate = useGate(project, "backUpVolumes")
  const data = useBackups(project).data
  const mine = data?.coverage.filter(
    (c) => c.target.kind === "volume" && claims.includes(c.target.name),
  )
  if (!data || !mine || mine.length === 0 || mine.some((c) => c.state === "unknown"))
    return undefined
  const latest = mine
    .flatMap((c) => c.points)
    .filter((run) => !run.error && run.outcome === "succeeded")
    .flatMap((run) => endOf(run) ?? [])
    .toSorted()
    .at(-1)
  const [claim] = claims
  if (latest || !claim || claims.length > 1 || !gate.open) return { latest }
  const schedule = scheduleOf(data, claim)
  if (schedule) return schedule.error ? {} : { offer: "now" }
  return k8upState(data) === "installed" && labelable(claim) ? { offer: "setUp" } : {}
}
