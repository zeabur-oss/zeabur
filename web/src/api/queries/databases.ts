import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { pace } from "@/api/query-client"
import { projectQuery } from "@/api/queries/projects"

/** A project's databases, from the answer that has its services. */
export const databasesQuery = (project: string) =>
  queryOptions({ ...projectQuery(project), select: ({ databases }) => databases })

/** A project's object stores, from the same answer. */
export const objectStorageQuery = (project: string) =>
  queryOptions({ ...projectQuery(project), select: ({ objectStorage }) => objectStorage })

type Store = Pick<Schemas.Database, "status" | "pods"> &
  Partial<Pick<Schemas.Database, "backups" | "restored">>

/** Whether one of a project's databases is on its way: it changes, a member that should run is not
 * up, or a backup of it runs. As the server says it of services (`inProgress`). */
export const starting = (stores: Store[] = []) =>
  stores.some(
    ({ status, pods, backups, restored }) =>
      restored?.stage === "restoring" ||
      status.health === "progress" ||
      pods.some(
        (pod) =>
          !pod.terminating &&
          pod.phase !== "Failed" &&
          (pod.health === "fail" || pod.health === "warn"),
      ) ||
      backups?.runs.some((run) => run.outcome === "running"),
  )

/** A project's databases with their backups and restores, for the page of a database and the backup
 * screens. A page that only lists them reads `databasesQuery`. */
export const databaseBackupsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "databases"],
    queryFn: async ({ signal }) => await zeabur.getProjectDatabases(project, { signal }),
    refetchInterval: (query) =>
      pace(project, query, starting(query.state.data?.items), query.state.data?.errors),
  })
