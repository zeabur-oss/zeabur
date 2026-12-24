import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { databasesQuery } from "@/api/queries"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { engineVersion } from "@/model/database-parts"
import { creatable, dbWord, type Database } from "@/model/databases"

export const useDatabases = (project: string) => useQuery(databasesQuery(project))

/** Engines whose operator is installed and readable, and which Zeabur creates databases of. */
export const installedEngines = (data: Schemas.ProjectDatabases) =>
  creatable(data.operators)
    .filter((o) => !o.error)
    .map((o) => o.engine)

export function DatabaseState({
  database,
  size = "sm",
  counts = false,
}: {
  database: Database
  size?: "sm" | "md"
  /** The ready count after the word, as a service's header shows it. */
  counts?: boolean
}) {
  const t = useT()
  const word = t(dbWord(database.status))
  if (counts)
    return (
      <StatusPill health={database.status.health} size={size}>
        {word}
        <span className="opacity-70">{`${database.ready}/${database.members}`}</span>
      </StatusPill>
    )
  return (
    <StatusPill health={database.status.health} size={size}>
      {database.status.word === "ready" || database.members <= 1
        ? word
        : `${word}${t("common.sep")}${t("db.membersReady", database.ready, database.members)}`}
    </StatusPill>
  )
}

/** `MongoDB 7.0`, with the image's own tag (`7.0.43-23`) on hover. */
export function EngineVersion({ database }: { database: Database }) {
  const label = engineVersion(database)
  if (!database.version || label.endsWith(` ${database.version}`)) return <>{label}</>
  return (
    <Tooltip content={<span className="type-mono">{database.version}</span>}>
      <span>{label}</span>
    </Tooltip>
  )
}
