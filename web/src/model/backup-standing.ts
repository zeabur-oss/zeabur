// How a database's backups stand, in words, from what the server concluded.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { fails } from "@/model/backup-state"
import { backsUp, lastRun, type Database } from "@/model/databases"
import type { Health } from "@/model/service"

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
): { tone: Health; headline: string; outlook: string } => ({
  tone: database.backups.standing.health,
  headline: headline(t, database, day),
  outlook: outlook(t, database, day),
})

export const isStalled = (database: Database, run: Schemas.BackupRun) =>
  (database.backups.standing.stalled ?? []).includes(run.name)

/** What the newest run alone does not say, such as a failing log archive, is said by the standing. */
export function backupTrouble(database: Database) {
  if (!backsUp(database.engine)) return undefined
  const { standing } = database.backups
  const run = standing.missedSchedule ? undefined : lastRun(database)
  if (standing.state !== "unknown" && run?.startedAt) {
    if (isStalled(database, run)) return { as: "unfinished", at: run.startedAt } as const
    if (run.outcome === "failed")
      return { as: "failed", at: run.finishedAt ?? run.startedAt } as const
  }
  return standing.state === "unknown" || fails(standing) ? ({ as: "standing" } as const) : undefined
}
