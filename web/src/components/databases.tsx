import { useQuery } from "@tanstack/react-query"

import { databasesQuery } from "@/api/queries/databases"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { engineVersion } from "@/model/database-parts"
import { dbWord, type DatabaseSummary } from "@/model/databases"

export const useDatabases = (project: string) => useQuery(databasesQuery(project))

export function DatabaseState({ database }: { database: DatabaseSummary }) {
  const t = useT()
  const word = t(dbWord(database.status))
  return (
    <StatusPill health={database.status.health} size="sm">
      {database.status.word === "ready" || database.members <= 1
        ? word
        : `${word}${t("common.sep")}${t("db.membersReady", database.ready, database.members)}`}
    </StatusPill>
  )
}

/** `MongoDB 7.0`, with the image's own tag (`7.0.43-23`) on hover. */
export function EngineVersion({ database }: { database: DatabaseSummary }) {
  const label = engineVersion(database)
  if (!database.version || label.endsWith(` ${database.version}`)) return <>{label}</>
  return (
    <Tooltip content={<span className="type-mono">{database.version}</span>}>
      <span>{label}</span>
    </Tooltip>
  )
}
