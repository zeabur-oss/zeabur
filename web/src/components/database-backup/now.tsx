// Taking a backup of a database now, and whether backups can be started at all.
import ArchiveIcon from "~icons/ph/archive"

import * as zeabur from "@/api/zeabur"
import { ActButton, type Act } from "@/components/act"
import { useGate } from "@/components/gate"
import { useDraftPlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { backUpNowSummary, backupFieldsUnknown } from "@/model/database-backups"
import { type Database } from "@/model/databases"

/** Backups are known to be off, so starting them overwrites none that could not be read. */
export const startable = (database: Database) =>
  !backupFieldsUnknown(database) &&
  !["unknown", "notInstalled"].includes(database.backups.standing.state)

/** Taking a backup of a database now; nothing where that can't work. */
export function useBackUpNow(project: string, database: Database) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "backUpDatabases")
  // A base backup needs the log that is not archived, so it would fail too.
  if (!database.backupAbilities?.onDemand || database.backups.archiveFailure)
    return { act: undefined, dialog: null }
  const act: Act = {
    label: t("db.backup.now"),
    itemIcon: ArchiveIcon,
    gate,
    blocked: database.backups.ready ? undefined : t("db.backup.starting"),
    run: () =>
      planner.ask(zeabur.planDatabaseBackupNow(project, database.engine, database.name), {
        title: t("db.backup.planNow", database.name),
        summary: backUpNowSummary(t, database),
      }),
  }
  return { act, dialog: planner.dialog }
}

export function BackUpNow({
  project,
  database,
  size,
  name,
}: {
  project: string
  database: Database
  size?: "sm"
  /** The database, where the button is one of a list. */
  name?: string
}) {
  const { act, dialog } = useBackUpNow(project, database)
  if (!act) return null
  return (
    <>
      <ActButton act={act} variant="secondary" size={size} name={name} />
      {dialog}
    </>
  )
}
