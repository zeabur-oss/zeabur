import { useBackups } from "@/components/backups"
import { useGate } from "@/components/gate"
import { k8upState, labelable, scheduleOf } from "@/model/volume-backups"

export interface DiskBackup {
  /** The time every one of the disks can be restored to; absent when one of them has none. */
  latest?: string
  /** What the person can do about a disk without one: start the schedule's backup now, or set a
   * schedule up. */
  offer?: "now" | "setUp"
}

/** The backups of the disks behind `claims`; `undefined` while they are not known. */
export function useDiskBackup(project: string, claims: readonly string[]): DiskBackup | undefined {
  const gate = useGate(project, "backUpVolumes")
  const data = useBackups(project).data
  if (!data) return undefined
  const mine = claims.map((claim) =>
    data.coverage.find((c) => c.target.kind === "volume" && c.target.name === claim),
  )
  if (mine.some((c) => !c?.restorableTo && (c?.state ?? "unknown") === "unknown")) return undefined
  const times = mine.flatMap((c) => c?.restorableTo ?? [])
  const latest = times.length === claims.length ? times.toSorted()[0] : undefined
  const [claim] = claims
  if (latest || !claim || claims.length > 1 || !gate.open) return { latest }
  const schedule = scheduleOf(data, claim)
  if (schedule) return schedule.error ? {} : { offer: "now" }
  return k8upState(data) === "installed" && labelable(claim) ? { offer: "setUp" } : {}
}
