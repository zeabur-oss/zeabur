// PROTOTYPE (VITE_PROTO_BACKUPS=1): what the server would answer once it places objects
// (zeabur#1350) and keeps one state per backup target (zeabur#1297). Built here from today's
// backups and databases responses.
import type { Schemas } from "@/api/client"

type Run = Schemas.BackupRun

export interface Point {
  name: string
  at?: string | null
  outcome: Schemas.BackupOutcome
  message?: string | null
  object?: Schemas.ObjectLink | null
  /** Started by hand, not by the schedule. */
  manual: boolean
}

export interface BackupTarget {
  kind: "volume" | "database"
  name: string
  /** The newest point decides; older failures stay in the history only. */
  state: "ok" | "failing" | "running" | "none"
  newest?: Point
  lastGood?: Point
  points: Point[]
  schedule?: Schemas.BackupSchedule
  /** Kept by the database's backup store, not by a schedule's count. */
  retention?: string | null
  destination?: string | null
  /** A whole-project backup that also covers this target. */
  coveredBy: { provider: string; name: string; last?: Point }[]
}

const at = (r: Run) => r.finishedAt ?? r.startedAt
const newestFirst = (a: Point, b: Point) => (b.at ?? "").localeCompare(a.at ?? "")

function pointOf(run: Run, schedule?: Schemas.BackupSchedule): Point {
  const scheduled = schedule ? run.name.startsWith(schedule.name.split("/").pop() ?? "") : false
  return {
    name: run.name,
    at: at(run),
    outcome: run.outcome,
    message: run.message,
    object: run.object,
    manual: !scheduled,
  }
}

function targetOf(
  kind: BackupTarget["kind"],
  name: string,
  runs: Run[],
  schedule: Schemas.BackupSchedule | undefined,
  coveredBy: BackupTarget["coveredBy"],
  store?: { retention?: string | null; destination?: string | null },
): BackupTarget {
  const points = runs.map((r) => pointOf(r, schedule)).toSorted(newestFirst)
  const newest = points[0]
  return {
    kind,
    name,
    state: !newest
      ? "none"
      : newest.outcome === "running"
        ? "running"
        : newest.outcome === "failed" || newest.outcome === "partiallyFailed"
          ? "failing"
          : "ok",
    newest,
    lastGood: points.find((p) => p.outcome === "succeeded"),
    points,
    schedule,
    retention: store?.retention,
    destination: store?.destination ?? schedule?.destination,
    coveredBy,
  }
}

/** One target per backed-up volume and database. */
export function backupTargets(
  backups?: Schemas.ProjectBackups,
  databases?: readonly Schemas.Database[],
): BackupTarget[] {
  const whole = (backups?.coverage ?? [])
    .filter((c) => c.target.kind === "namespace")
    .flatMap((c) =>
      c.scheduledBy.map((by) => {
        const [provider = "", name = ""] = by.split(":")
        return { provider, name, last: c.lastRun ? pointOf(c.lastRun) : undefined }
      }),
    )
  const volumes = (backups?.coverage ?? [])
    .filter((c) => c.target.kind === "volume")
    .map((c) => {
      const runs = backups!.runs.filter((r) =>
        r.targets.some((t) => t.kind === "volume" && t.name === c.target.name),
      )
      const schedule = backups!.schedules.find((s) =>
        s.targets.some((t) => t.kind === "volume" && t.name === c.target.name),
      )
      return targetOf("volume", c.target.name, runs, schedule, whole)
    })
  const dbs = (databases ?? [])
    .filter((d) => d.backups.schedules.length > 0 || d.backups.runs.length > 0)
    .map((d) =>
      targetOf(
        "database",
        d.name,
        d.backups.runs,
        d.backups.schedules[0],
        whole,
        d.backups.store ?? {},
      ),
    )
  return [...volumes, ...dbs]
}
