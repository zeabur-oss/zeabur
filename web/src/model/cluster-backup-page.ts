// What Cluster → Backups says: each project's row, the one cause worth acting on, and one history
// of backups and restores. The server concludes; this joins it.
import type { Schemas } from "@/api/client"
import { listItems } from "@/lib/status"
import { covers, mainSchedule, scheduleSetup, takenAt } from "@/model/cluster-backups"

type Data = Schemas.ClusterBackups
type Point = Schemas.ProjectRestorePoint

export interface ProjectRow {
  project: string
  /** Only the backups still hold it. */
  deleted: boolean
  /** When the newest backup that brings all of it back ended. */
  restorableTo?: string
  /** The backups it can be restored from, newest first. */
  points: Point[]
  /** Its volumes and databases no finished backup holds. */
  missing: string[]
  /** Those whose newest backup failed. */
  failing: string[]
  /** The last backup of the whole project failed. */
  failed: boolean
  /** Something of it could not be read, so none and not read are not the same. */
  unread: boolean
}

const uniq = (names: string[]) => [...new Set(names)]

function liveRow(p: Schemas.BackupProject): ProjectRow {
  return {
    project: p.project,
    deleted: false,
    restorableTo: p.restorableTo ?? undefined,
    points: p.points,
    missing: uniq(
      p.data.filter((d) => !d.backedUp && d.state !== "unknown").map((d) => d.target.name),
    ),
    failing: uniq(
      p.targets
        .filter((c) => c.state === "failing" && c.target.kind !== "namespace")
        .map((c) => c.target.name),
    ),
    failed: p.targets.some((c) => c.state === "failing" && c.target.kind === "namespace"),
    unread:
      p.errors.length > 0 || [...p.data, ...p.targets].some((held) => held.state === "unknown"),
  }
}

function deletedRow(p: Schemas.DeletedProject): ProjectRow {
  return {
    project: p.project,
    deleted: true,
    restorableTo: p.points.find((point) => !point.partial)?.at,
    points: p.points,
    missing: [],
    failing: [],
    failed: false,
    unread: false,
  }
}

/** The projects there are, then the deleted ones. One that a restore just brought back is not
 * deleted, although the list of deleted projects may be older. */
export const projectRows = (
  live: readonly Schemas.BackupProject[],
  deleted: readonly Schemas.DeletedProject[],
): ProjectRow[] => {
  const names = new Set(live.map((p) => p.project))
  return [...live.map(liveRow), ...deleted.filter((p) => !names.has(p.project)).map(deletedRow)]
}

/** The projects one backup can bring back, with that backup among the times of each. */
export const rowsOfBackup = (
  rows: readonly ProjectRow[],
  held: Pick<Schemas.BackupHolds, "point" | "live" | "deleted">,
): ProjectRow[] => {
  const at = (project: string, deleted: boolean): ProjectRow => {
    const row =
      rows.find((r) => r.project === project && r.deleted === deleted) ??
      deletedRow({ project, points: [] })
    const known = row.points.some((p) => p.backup === held.point.backup)
    return { ...row, deleted, points: known ? row.points : [...row.points, held.point] }
  }
  return [...held.live.map((p) => at(p, false)), ...held.deleted.map((p) => at(p, true))]
}

/** The backup a restore starts with: the newest one that brings everything back. */
export const firstPoint = (points: readonly Point[]) => points.find((p) => !p.partial) ?? points[0]

/** The point a restore uses: the chosen one, nothing once that one is gone, or the one it starts
 * with while none is chosen. */
export const chosenPoint = (points: readonly Point[], backup: string | undefined) =>
  backup === undefined ? firstPoint(points) : points.find((p) => p.backup === backup)

export type CauseKind =
  | "location"
  | "serverDown"
  | "noLocation"
  | "noSchedule"
  | "failed"
  | "partial"
  | "paused"
  | "scheduleRefused"
  | "missed"
  | "timesUnknown"
  | "data"
  | "unknown"
  | "otherKey"
  | "unread"
  | "waiting"
  | "running"
  | "ok"

export interface Cause {
  kind: CauseKind
  tone: "ok" | "warn" | "fail" | "progress" | "idle"
  /** The storage location that is at fault, by the name the person knows it. */
  location?: { name: string; problem?: Schemas.VeleroLocationProblem }
  since?: string
  /** The schedule whose times Zeabur can't work out. */
  schedule?: string
  /** How many projects it stops being backed up, or, for `data`, has failing data. */
  affected: number
  /** The projects with failing data. */
  projects: string[]
}

/** The name of a location: the saved destination its keys came from, else its own. */
export const locationName = (data: Data, location: Schemas.VeleroLocation) =>
  (location.default ? data.keysFrom : undefined) ?? location.name

function brokenLocation(data: Data): Schemas.VeleroLocation | undefined {
  const locations = (listItems(data.locations) ?? []).filter((l) => !l.error)
  const failed = listItems(data.backups)?.find((b) => b.name === data.verdict.backup)
  const used = failed?.location ?? mainSchedule(data)?.location
  return (
    locations.find((l) => l.phase === "Unavailable" && l.name === used) ??
    locations.find((l) => l.phase === "Unavailable" && l.default)
  )
}

const KINDS: Record<Data["verdict"]["state"], CauseKind | undefined> = {
  notInstalled: "unknown",
  unknown: "unknown",
  noLocation: "noLocation",
  locationUnavailable: "location",
  noSchedule: "noSchedule",
  paused: "paused",
  scheduleRefused: "scheduleRefused",
  missed: "missed",
  waiting: "waiting",
  running: "running",
  failed: "failed",
  unread: "unread",
  ok: "ok",
}

const TONES: Record<CauseKind, Cause["tone"]> = {
  location: "fail",
  serverDown: "fail",
  noLocation: "warn",
  noSchedule: "warn",
  failed: "fail",
  partial: "warn",
  paused: "warn",
  scheduleRefused: "fail",
  missed: "fail",
  timesUnknown: "idle",
  data: "warn",
  unknown: "idle",
  otherKey: "warn",
  unread: "warn",
  waiting: "progress",
  running: "progress",
  ok: "ok",
}

/** The kinds that stop every project the schedule covers. */
const STOPS: readonly CauseKind[] = [
  "location",
  "serverDown",
  "noLocation",
  "noSchedule",
  "failed",
  "partial",
  "paused",
  "scheduleRefused",
  "missed",
]

function ofVerdict(data: Data): CauseKind {
  const kind = KINDS[data.verdict.state] ?? "unknown"
  if (kind === "unknown" && data.verdict.schedule) return "timesUnknown"
  if (kind !== "failed") return kind
  const failed = listItems(data.backups)?.find((b) => b.name === data.verdict.backup)
  return failed?.outcome === "partiallyFailed" ? "partial" : kind
}

/** The new backups go as planned, so the projects and the older backups are looked at. */
const GOING: ReadonlySet<CauseKind> = new Set(["ok", "running", "unread"])

function kindOf(data: Data, failing: ProjectRow[], unread: boolean, otherKey: boolean): CauseKind {
  if (!data.serverAvailable) return "serverDown"
  const kind = ofVerdict(data)
  if (!GOING.has(kind)) return kind
  if (failing.length > 0) return "data"
  if (unread) return "unknown"
  const needsKey = kind === "unread" ? data.unread.every((b) => b.otherKey) : otherKey
  return needsKey && kind !== "running" ? "otherKey" : kind
}

/** The one thing to say first: what stops backups, else whose data fails, else how it goes.
 * `read` when the last read of the projects worked, `otherKey` when a listed backup was made with
 * another backup key. */
export function causeOf(
  data: Data,
  rows: readonly ProjectRow[],
  read: boolean,
  otherKey = false,
): Cause {
  const live = rows.filter((r) => !r.deleted)
  const failing = live.filter((r) => r.failed || r.failing.length > 0)
  const unread = !read || live.some((r) => r.unread)
  const kind = kindOf(data, failing, unread, otherKey)
  const schedule = mainSchedule(data)
  const stopped = live.filter((r) => !schedule || covers(schedule, r.project))
  const location = kind === "location" ? brokenLocation(data) : undefined
  return {
    kind,
    tone: TONES[kind],
    location: location && {
      name: locationName(data, location),
      problem: location.problem ?? undefined,
    },
    since: data.verdict.since ?? undefined,
    schedule: data.verdict.schedule ?? undefined,
    affected: kind === "data" ? failing.length : STOPS.includes(kind) ? stopped.length : 0,
    projects: failing.map((r) => r.project),
  }
}

export type NextStep =
  | "updateKeys"
  | "checkLocation"
  | "addLocation"
  | "addSchedule"
  | "resume"
  | "backupNow"
  | "openVelero"
  | "details"
  | "openProject"

const STEPS: Partial<Record<Cause["kind"], NextStep>> = {
  serverDown: "openVelero",
  noLocation: "addLocation",
  noSchedule: "addSchedule",
  paused: "resume",
  scheduleRefused: "addSchedule",
  missed: "openVelero",
  failed: "details",
  partial: "details",
  data: "openProject",
  otherKey: "openVelero",
  waiting: "backupNow",
  ok: "backupNow",
}

/** The one step for a cause. Only the schedule Zeabur set up can be resumed or run now. */
export function nextStep(data: Data, cause: Cause): NextStep | undefined {
  const step = STEPS[cause.kind]
  if ((step === "resume" || step === "backupNow") && !mainSchedule(data))
    return step === "resume" && scheduleSetup(data) === "none" ? "addSchedule" : undefined
  if (cause.kind !== "location") return step
  return cause.location?.problem === "accessDenied" ? "updateKeys" : "checkLocation"
}

export type HistoryEntry =
  | { type: "backup"; at?: string; backup: Schemas.VeleroBackup }
  | { type: "restore"; at?: string; restore: Schemas.VeleroRestore }

/** Backups and restores, newest first; one with no time comes first, as it has not started. */
export function historyOf(data: Data): HistoryEntry[] {
  const backups = (listItems(data.backups) ?? []).map((backup): HistoryEntry => ({
    type: "backup",
    at: takenAt(backup) ?? undefined,
    backup,
  }))
  const restores = (listItems(data.restores) ?? []).map((restore): HistoryEntry => ({
    type: "restore",
    at: restore.startedAt ?? undefined,
    restore,
  }))
  const time = (e: HistoryEntry) => (e.at ? Date.parse(e.at) : Number.POSITIVE_INFINITY)
  return [...backups, ...restores].toSorted((a, b) => time(b) - time(a))
}
