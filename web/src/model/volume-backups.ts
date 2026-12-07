// A volume's backups with K8up. The server builds the changes that set a schedule up
// (`planVolumeBackups`); this module reads schedules and builds the one-off changes.
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { DEFAULT_TIME } from "@/lib/backup-time"
import {
  backupName,
  targetProblems,
  type BackupTarget,
  type TargetProblem,
} from "@/model/databases"
import { providerState, type ProviderState } from "@/lib/status"

type Change = Schemas.Change
type ProjectBackups = Schemas.ProjectBackups
type Schedule = Schemas.BackupSchedule
type Service = Pick<Schemas.Service, "runAs" | "podSecurity">

/** Who K8up's backup and prune pods run as: the service's own user. */
export type BackupUser = Schemas.BackupUser

/** Root only when the service may run as root itself: it sets user 0, or it sets no user and
 * does not meet the restricted level. */
export function backupUser(service: Service): BackupUser {
  const { user, group, fsGroup } = service.runAs ?? {}
  if (user === 0 || (user == null && service.podSecurity !== "restricted")) return { type: "root" }
  return {
    type: "user",
    ...(user == null ? {} : { user }),
    ...(group == null ? {} : { group }),
    ...(fsGroup == null ? {} : { fsGroup }),
  }
}

export interface VolumeTarget extends BackupTarget {
  /** The newest backups to keep, whatever their age. */
  keepLast: number
  /** One backup a week, for this many weeks. */
  keepWeekly: number
}

export const newVolumeTarget = (): VolumeTarget => ({
  endpoint: "",
  bucket: "",
  path: "",
  region: "",
  accessKey: "",
  secretKey: "",
  time: DEFAULT_TIME,
  keepDays: 7,
  keepLast: 3,
  keepWeekly: 4,
})

const count = (n: number, max: number) => Number.isInteger(n) && n >= 0 && n <= max

export function volumeTargetProblems(target: VolumeTarget): TargetProblem[] {
  const problems = targetProblems(target)
  if (
    !problems.includes("keep") &&
    !(
      count(target.keepLast, rules["VolumeBackupForm.keepLast"].maximum) &&
      count(target.keepWeekly, rules["VolumeBackupForm.keepWeekly"].maximum)
    )
  )
    problems.push("keep")
  return problems
}

/** A label value has at most 63 characters. */
export const labelable = (claim: string) => claim.length <= 63

const scheduleName = (claim: string) => `${claim}-backup`

const create = (object: Record<string, unknown>): Change => ({
  op: "create",
  object: { ...object },
})

/** The form as `planVolumeBackups` takes it. */
export function volumeBackupForm(target: VolumeTarget, as: BackupUser): Schemas.VolumeBackupForm {
  const { endpoint, bucket, path, region, time, keepDays, keepLast, keepWeekly } = target
  return {
    endpoint,
    bucket,
    path,
    region,
    keys:
      target.destination === undefined
        ? { type: "typed", accessKey: target.accessKey, secretKey: target.secretKey }
        : { type: "destination", name: target.destination },
    time,
    keepDays,
    keepLast,
    keepWeekly,
    as,
  }
}

const coversClaim = (schedule: Schedule, claim: string) =>
  schedule.targets.some((t) => t.kind === "volume" && t.name === claim)

/** The K8up schedule that backs `claim` up, preferring the one made for it alone. */
export function scheduleOf(
  data: Pick<ProjectBackups, "schedules">,
  claim: string,
): Schedule | undefined {
  const k8up = data.schedules.filter((s) => s.provider === "k8up" && coversClaim(s, claim))
  return k8up.find((s) => s.name.endsWith(`/${scheduleName(claim)}`)) ?? k8up[0]
}

/** Whether `schedule` is the one made for `claim` alone, so stopping it stops nothing else. */
export const ownSchedule = (schedule: Schedule, claim: string) =>
  schedule.name.endsWith(`/${scheduleName(claim)}`)

/** The deletes that stop `schedule`. The Secret stays: its password restores the backups taken. */
export function stopVolumeBackups(schedule: Schedule): Change[] {
  const name = schedule.name.slice(schedule.name.indexOf("/") + 1)
  const runNow = schedule.runNow as { spec?: { podConfigRef?: { name?: string } } } | undefined
  const podConfig = runNow?.spec?.podConfigRef?.name
  const k8up = (resource: string) => ({ group: "k8up.io", version: "v1", resource })
  return [
    { op: "delete", resource: k8up("schedules"), name },
    ...(podConfig
      ? [{ op: "delete" as const, resource: k8up("podconfigs"), name: podConfig }]
      : []),
  ]
}

/** One backup of `claim` now, as its schedule would take it. */
export function backUpVolumeNow(schedule: Schedule, claim: string, now: Date): Change[] {
  const object = schedule.runNow as Record<string, unknown> | undefined
  if (!object) return []
  return [create({ ...object, metadata: { name: backupName(claim, now) } })]
}

export const k8upOf = (data: ProjectBackups) => data.providers.find((p) => p.module === "k8up")

export const k8upState = (data: ProjectBackups): ProviderState => {
  const k8up = k8upOf(data)
  return k8up ? providerState(k8up.error) : "not-installed"
}

type Workload = Schemas.WorkloadRef

/** The workload mounts `to` in place of `from`, stopping before it starts again. */
export const swapToVolume = (workload: Workload, from: string, to: string): Change[] => [
  { op: "swapClaim", workload, from, to },
]
