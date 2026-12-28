// How a database's backups stand, in words, from what the server concluded.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { backsUp, lastRun, type Database } from "@/model/databases"
import type { Tone } from "@zeabur-oss/design-system/variants/tone"

type Standing = Schemas.DatabaseBackupStanding

const TONE = {
  ok: "ok",
  waiting: "progress",
  failing: "warn",
  stalled: "warn",
  unscheduled: "warn",
  off: "warn",
  notInstalled: "warn",
  unknown: "idle",
} as const satisfies Record<Standing["state"], Tone>

/** The headline: how far back the data can come, or why it cannot. */
function headline(t: Translate, { backups }: Database, day: (iso: string) => string) {
  const { state, restorableTo } = backups.standing
  if (restorableTo) return t("dbBackups.restorableTo", day(restorableTo))
  if (state === "unknown") return t("dbBackups.unknown")
  if (state === "waiting") return t("dbBackups.first")
  if ((state === "off" || state === "notInstalled") && backups.runs.length === 0)
    return t("backups.none")
  return t("dbBackups.nothing")
}

/** Whether new data is still backed up, where a backup can be restored and where none can. */
const OUTLOOK = {
  failing: ["dbBackups.failing", "dbBackups.failingNone"],
  stalled: ["dbBackups.stalled", "dbBackups.stalled"],
  unscheduled: ["dbBackups.unscheduled", "dbBackups.unscheduled"],
  off: ["dbBackups.off", "dbBackups.offNone"],
  notInstalled: ["dbBackups.offNone", "dbBackups.offNone"],
} as const

function unknownOutlook({ standing, runs }: Database["backups"]) {
  if (standing.restorableTo && !standing.errors?.length && runs.length > 0)
    return "dbBackups.scheduleUnknown"
  return standing.restorableTo ? "dbBackups.partlyRead" : "dbBackups.unread"
}

/** The line under the headline. */
function outlook(t: Translate, { backups }: Database, day: (iso: string) => string) {
  const { state, restorableTo, nextAt, missedSchedule, failingSince } = backups.standing
  if (missedSchedule && failingSince)
    return t("dbBackups.missedSince", missedSchedule, day(failingSince))
  if (state === "unknown") return t(unknownOutlook(backups))
  if (state !== "ok" && state !== "waiting") return t(OUTLOOK[state][restorableTo ? 0 : 1])
  if (!backups.ready) return t("db.backup.starting")
  return nextAt ? t("dbBackups.next", day(nextAt)) : t("dbBackups.scheduled")
}

export const backupStanding = (
  t: Translate,
  database: Database,
  day: (iso: string) => string,
): { tone: Tone; headline: string; outlook: string } => ({
  tone: TONE[database.backups.standing.state],
  headline: headline(t, database, day),
  outlook: outlook(t, database, day),
})

export const isStalled = (database: Database, run: Schemas.BackupRun) =>
  (database.backups.standing.stalled ?? []).includes(run.name)

/** A schedule warning takes precedence over the newest run. */
export function backupTrouble(database: Database) {
  if (!backsUp(database.engine)) return undefined
  const { state, missedSchedule } = database.backups.standing
  if (missedSchedule || state === "unknown") return { as: "standing" } as const
  const run = lastRun(database)
  if (!run?.startedAt) return undefined
  if (isStalled(database, run)) return { as: "unfinished", at: run.startedAt } as const
  return run.outcome === "failed"
    ? ({ as: "failed", at: run.finishedAt ?? run.startedAt } as const)
    : undefined
}
