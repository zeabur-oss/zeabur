// PROTOTYPE (VITE_PROTO_BACKUPS=1): each failing backup target once, with the page that owns it.
import { useQueries } from "@tanstack/react-query"
import type { LinkProps } from "@tanstack/react-router"

import { backupsQuery, databasesQuery, projectQuery } from "@/api/queries"
import { databaseLink, serviceLink } from "@/lib/place"
import { backupsPrototype } from "@/model/backup-parts.prototype"
import { backupTargets, type BackupTarget } from "@/model/backup-targets.prototype"

export interface BackupProblem {
  project: string
  target: BackupTarget
  link?: LinkProps
}

export function useBackupProblems(projects: readonly string[]): BackupProblem[] {
  const on = backupsPrototype ? projects : []
  const docs = useQueries({
    queries: on.map((p) => ({ ...projectQuery(p), select: undefined })),
  })
  const backups = useQueries({ queries: on.map((p) => backupsQuery(p)) })
  const databases = useQueries({ queries: on.map((p) => databasesQuery(p)) })
  return on.flatMap((project, i) => {
    const dbs = databases[i]?.data?.items ?? []
    return backupTargets(backups[i]?.data, dbs)
      .filter((target) => target.state === "failing")
      .map((target) => {
        if (target.kind === "database") {
          const db = dbs.find((d) => d.name === target.name)
          return {
            project,
            target,
            link: db && databaseLink(project, db, "backups"),
          }
        }
        const service = docs[i]?.data?.services.find((s) =>
          (s.containers ?? []).some((c) =>
            (c.mounts ?? []).some((m) => m.claimName === target.name),
          ),
        )
        return {
          project,
          target,
          link: service && serviceLink(project, service, { tab: "storage" }),
        }
      })
  })
}
