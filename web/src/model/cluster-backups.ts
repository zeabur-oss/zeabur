// The cluster's Velero backups as the Backups tab tells them: one verdict first, then where
// backups go, when they run, and how each went.
import { type BackupTime, backupCron, backupTimeOf, newTime } from "@/lib/backup-time"
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { rules } from "@/api/rules"
import { getDownloadClusterBackupUrl } from "@/api/zeabur"
import { listItems, type Listed } from "@/lib/status"
import { fits } from "@/model/rules"
import { type Destination, joinFolder } from "@/model/s3-destinations"
import type { Health } from "@/model/service"

type Data = Schemas.ClusterBackups
type Backup = Schemas.VeleroBackup
type Location = Schemas.VeleroLocation
type Schedule = Schemas.VeleroSchedule

export function scopeWords(
  t: Translate,
  { namespaces, excluded }: Pick<Schedule, "namespaces" | "excluded">,
  all: string,
) {
  const requested =
    namespaces.length === 0 || namespaces.includes("*") ? all : t("common.list", namespaces)
  return excluded.length
    ? t("clusterBackups.except", requested, t("common.list", excluded))
    : requested
}

/** The location Zeabur edits: the default one, else the one named `default`. */
export function mainLocation(data: Data): Location | undefined {
  const readable = (listItems(data.locations) ?? []).filter((l) => !l.error)
  return readable.find((l) => l.default) ?? readable.find((l) => l.name === "default")
}

/** The objects that do not match their definition, with why, as the page names them. */
export function unreadableObjects(data: Data): { name: string; error: Schemas.Status }[] {
  const lists: Listed<{ name: string; error?: Schemas.Status | null }>[] = [
    data.locations,
    data.schedules,
    data.backups,
    data.restores,
  ]
  return lists
    .flatMap((list) => listItems(list) ?? [])
    .flatMap((o) => (o.error ? [{ name: o.name, error: o.error }] : []))
}

/** The schedule Zeabur set up; another one is shown, not edited. */
export function mainSchedule(data: Data): Schedule | undefined {
  return listItems(data.schedules)?.find((s) => s.zeabur && !s.error)
}

/** The schedules the page only lists: set up elsewhere, or not read. */
export const otherSchedules = (data: Data): Schedule[] =>
  (listItems(data.schedules) ?? []).filter((s) => !s.zeabur || s.error)

/** Whether the page's own location or schedule is set. `unread`: one may exist, but the list or an
 * object in it was not read, so the page must not offer to create it. */
export type Setup = "set" | "none" | "unread"

function setupOf<T extends Location | Schedule>(main: T | undefined, list: Listed<T>): Setup {
  if (main) return "set"
  return listItems(list)?.every((o) => !o.error) ? "none" : "unread"
}

export const locationSetup = (data: Data): Setup => setupOf(mainLocation(data), data.locations)

export const scheduleSetup = (data: Data): Setup => setupOf(mainSchedule(data), data.schedules)

/** The location a schedule's backups go to, when Velero has it. */
export function scheduleLocation(data: Data, schedule: Schedule): Location | undefined {
  return listItems(data.locations)?.find((l) => l.name === schedule.location)
}

/** How a location shows: the state the server worked out, never its reachability alone. */
export function locationBadge(t: Translate, location: Location): { health: Health; label: string } {
  switch (location.state) {
    case "ok":
      return { health: "ok", label: t("clusterBackups.phase.available") }
    case "failing":
      return location.phase === "Unavailable"
        ? { health: "fail", label: t("clusterBackups.phase.unavailable") }
        : { health: "fail", label: t("clusterBackups.phase.lastFailed") }
    case "waiting":
      return { health: "idle", label: t("clusterBackups.phase.noBackup") }
    case "unknown":
      return location.phase == null
        ? { health: "idle", label: t("clusterBackups.phase.unknown") }
        : { health: "idle", label: t("clusterBackups.phase.backupUnknown") }
    default:
      return { health: "idle", label: t("clusterBackups.phase.unknown") }
  }
}

export const outcomeHealth: Record<Schemas.BackupOutcome, Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
}

export interface LocationForm {
  bucket: string
  prefix: string
  region: string
  endpoint: string
  accessKeyId: string
  secretAccessKey: string
  /** CA certificates in PEM with typed keys; empty keeps what the location trusts. */
  caCert: string
  /** The S3 destination whose keys and CA the plan copies; typed keys when absent. */
  destination?: string
}

/** The fields `destination` fills, in a folder of its own; manual entry when absent. */
export const pickLocation = (destination?: Destination): Partial<LocationForm> =>
  destination
    ? {
        destination: destination.name,
        endpoint: destination.endpoint,
        bucket: destination.bucket,
        region: destination.region,
        prefix: joinFolder(destination.prefix, "velero"),
        accessKeyId: "",
        secretAccessKey: "",
        caCert: "",
      }
    : { destination: undefined }

export function locationForm(location: Location | undefined): LocationForm {
  return {
    bucket: location?.bucket ?? "",
    prefix: location?.prefix ?? "",
    region: location?.region ?? "",
    endpoint: location?.endpoint ?? "",
    accessKeyId: "",
    secretAccessKey: "",
    caCert: "",
  }
}

export type LocationProblem = "bucket" | "endpoint" | "prefix" | "keys" | "bothKeys"

/** Keys are needed for a new location; when editing, both or neither (keep the ones it has). */
export function locationProblems(form: LocationForm, editing: boolean): LocationProblem[] {
  const problems: LocationProblem[] = []
  if (!fits(form.bucket.trim(), rules["BackupsPlanRequest.location.bucket"]))
    problems.push("bucket")
  const endpoint = form.endpoint.trim()
  if (endpoint && !/^https?:\/\/[^\s/]+\S*$/.test(endpoint)) problems.push("endpoint")
  if (form.prefix.includes("..") || /\s/.test(form.prefix)) problems.push("prefix")
  if (form.destination === undefined) problems.push(...keyProblems(form, editing))
  return problems
}

function keyProblems(form: LocationForm, editing: boolean): LocationProblem[] {
  const id = form.accessKeyId.trim()
  const secret = form.secretAccessKey.trim()
  if (!editing && (!id || !secret)) return ["keys"]
  return editing && Boolean(id) !== Boolean(secret) ? ["bothKeys"] : []
}

export function locationRequest(form: LocationForm): Schemas.BackupsPlanRequest {
  return {
    op: "location",
    bucket: form.bucket.trim(),
    prefix: form.prefix.trim().replace(/^\/+|\/+$/g, ""),
    region: form.region.trim(),
    endpoint: form.endpoint.trim().replace(/\/+$/, ""),
    accessKeyId: form.accessKeyId.trim(),
    secretAccessKey: form.secretAccessKey.trim(),
    destination: form.destination,
    caCert: form.destination === undefined && form.caCert.trim() ? form.caCert.trim() : undefined,
  }
}

/** An endpoint that names a Service or a single-label host: storage in this cluster, lost with
 * it. */
export function insideCluster(endpoint: string): boolean {
  let host: string
  try {
    host = new URL(endpoint.trim()).hostname.toLowerCase()
  } catch {
    return false
  }
  if (!host) return false
  if (host.endsWith(".svc") || host.includes(".svc.") || host.endsWith(".cluster.local"))
    return true
  return !host.includes(".") && host !== "localhost" && !host.includes(":")
}

type Scope = "cluster" | "projects"

export interface ScheduleForm {
  /** When it runs, or `undefined` to keep a schedule written another way. */
  time: BackupTime | undefined
  keepDays: number | undefined
  scope: Scope
  namespaces: string[]
}

const DEFAULT_CRON = rules["BackupsPlanRequest.schedule.cron"].default
const KEEP_DAYS = rules["BackupsPlanRequest.schedule.keepDays"]

export function scheduleForm(schedule: undefined): ScheduleForm & { keepDays: number }
export function scheduleForm(schedule: Schedule | undefined): ScheduleForm
export function scheduleForm(schedule: Schedule | undefined): ScheduleForm {
  if (!schedule)
    return {
      time: newTime(),
      keepDays: KEEP_DAYS.default,
      scope: "cluster",
      namespaces: [],
    }
  return {
    time: backupTimeOf(schedule.cron),
    keepDays: schedule.keepDays ?? undefined,
    scope: schedule.namespaces.length === 0 ? "cluster" : "projects",
    namespaces: schedule.namespaces,
  }
}

export type ScheduleProblem = "keep" | "projects"

export function scheduleProblems(form: ScheduleForm): ScheduleProblem[] {
  const problems: ScheduleProblem[] = []
  const { minimum, maximum } = KEEP_DAYS
  if (
    form.keepDays !== undefined &&
    (!Number.isInteger(form.keepDays) || form.keepDays < minimum || form.keepDays > maximum)
  )
    problems.push("keep")
  if (form.scope === "projects" && form.namespaces.length === 0) problems.push("projects")
  return problems
}

export function scheduleRequest(
  form: ScheduleForm,
  current: Schedule | undefined,
): Schemas.BackupsPlanRequest {
  return {
    op: "schedule",
    cron: form.time === undefined ? (current?.cron ?? DEFAULT_CRON) : backupCron(form.time),
    ...(form.keepDays === undefined ? {} : { keepDays: form.keepDays }),
    namespaces: form.scope === "cluster" ? [] : [...form.namespaces].sort(),
  }
}
/** When a backup was taken: when it finished, else when it started. */
export const takenAt = (backup: Backup) => backup.finishedAt ?? backup.startedAt

/** Whether a namespace is in a schedule's or a backup's scope. */
export function covers(scope: { namespaces: string[]; excluded?: string[] }, namespace: string) {
  if (scope.excluded?.includes(namespace)) return false
  return (
    scope.namespaces.length === 0 ||
    scope.namespaces.includes("*") ||
    scope.namespaces.includes(namespace)
  )
}

/** Where a backup's contents download from: Zeabur fetches them from the location and streams
 * them, so no signed URL or key reaches the page. */
export const backupDownloadUrl = getDownloadClusterBackupUrl

/** The backup provider of `module` (`k8up`, `velero`). */
export const providerOf = (providers: Schemas.BackupProvider[] | undefined, module: string) =>
  providers?.find((p) => p.module === module)

/** The Secret a location's CA certificate is written to. */
const CA_SECRET = "zeabur-backup-ca"

/** What a plan's write is, as its line says it: "the storage keys", "project shop". */
export function writeThing(t: Translate, { target: write }: Schemas.ClusterWrite): string {
  switch (write.kind) {
    case "Backup":
    case "Restore":
    case "Namespace":
    case "ConfigMap":
      return t(`clusterBackups.thing.${write.kind}`, write.name)
    case "Secret":
      return t(
        write.name === CA_SECRET ? "clusterBackups.thing.caSecret" : "clusterBackups.thing.Secret",
      )
    default:
      return t(`clusterBackups.thing.${write.kind as "Secret"}`)
  }
}
