// PROTOTYPE (VITE_PROTO_BACKUPS=1): the project row counts what the user made, and says a failing
// backup once, instead of counting a database operator's backup CronJob as a healthy service.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

import { backupsQuery, databasesQuery, projectQuery } from "@/api/queries"
import { StatusDot } from "@/components/status"
import { withoutBackups } from "@/model/backup-parts.prototype"
import { backupTargets } from "@/model/backup-targets.prototype"
import { withoutDatabases } from "@/model/database-parts"
import type { Health } from "@/model/service"

export function ProjectHealthPrototype({
  project,
  fallback,
}: {
  project: string
  fallback: ReactNode
}) {
  const view = useQuery({ ...projectQuery(project), select: undefined })
  const backups = useQuery(backupsQuery(project))
  const databases = useQuery(databasesQuery(project))
  if (view.isError || backups.isError || databases.isError) return fallback
  if (!view.data || !backups.data || !databases.data)
    return <span className="text-xs text-secondary">—</span>
  const services = withoutBackups(withoutDatabases(view.data), backups.data).project.services
  if (services.length === 0 && databases.data.items.length === 0) return fallback
  const healthy = services.filter((s) => ["ok", "idle"].includes(s.status.health)).length
  const failing = backupTargets(backups.data, databases.data.items).filter(
    (b) => b.state === "failing",
  )
  const made =
    services.length > 0
      ? `${healthy}/${services.length} 個服務正常`
      : `${databases.data.items.length} 個資料庫`
  if (failing.length > 0)
    return (
      <Tooltip content={`${made}・${databases.data.items.length} 個資料庫`}>
        <span className="flex items-center gap-1.5 text-xs whitespace-nowrap text-main">
          <StatusDot health="fail" />
          {failing.length} 個備份失敗
        </span>
      </Tooltip>
    )
  const health: Health = healthy === services.length ? "ok" : "fail"
  return (
    <span className="flex items-center gap-1.5 text-xs whitespace-nowrap text-main">
      <StatusDot health={health} />
      <span className="tabular-nums">{made}</span>
    </span>
  )
}
