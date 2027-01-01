import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { reviewOnce, POLL, soon, CLUSTER_POLL } from "@/api/query-client"
import { objectLists } from "@/api/queries/objects"

/** The restore points and the other lists fail apart; each failure is read again. */
const restoreErrors = ({ error, errors, restores }: Schemas.VolumeRestores) =>
  [error, ...errors, ...restores.map((restore) => restore.logError)].filter((e) => !!e)

export const volumeRestoresQuery = (project: string, claim: string) =>
  queryOptions({
    queryKey: ["project", project, "volume-restores", claim],
    queryFn: async ({ signal }) => await zeabur.getVolumeRestores(project, claim, { signal }),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.restores.some((restore) => restore.outcome === "running"),
        query.state.data && restoreErrors(query.state.data),
      ),
  })

/** The disks on the backups page share K8up's lists and the project's StatefulSets. */
export const projectVolumeRestoresQuery = (project: string, claims: string[]) =>
  queryOptions({
    queryKey: ["project", project, "volume-restores", claims],
    enabled: claims.length > 0,
    queryFn: async ({ signal }) => {
      const reads = objectLists(claims).map((names) =>
        zeabur.listVolumeRestores(project, { claims: names }, { signal }),
      )
      return (await Promise.all(reads)).flatMap(({ items }) => items)
    },
    select: (items) => new Map(items.map(({ claim, read }) => [claim, read])),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.some(({ read }) =>
          read.restores.some((restore) => restore.outcome === "running"),
        ),
        query.state.data?.flatMap(({ read }) => restoreErrors(read)),
      ),
  })

/** Read only while the form of a restore over the disk is open. */
export const volumeUsersQuery = (project: string, claim: string) =>
  queryOptions({
    queryKey: ["project", project, "volume-users", claim],
    queryFn: async ({ signal }) => await zeabur.getVolumeUsers(project, claim, { signal }),
    staleTime: 0,
    refetchInterval: POLL,
  })

export const clusterBackupsQuery = queryOptions({
  queryKey: ["cluster", "backups"],
  queryFn: async ({ signal }) => await zeabur.getClusterBackups({ signal }),
  refetchOnWindowFocus: "always",
  refetchInterval: ({ state: { data } }) =>
    !!data &&
    [data.backups, data.restores].some(
      (list) => "items" in list && list.items.some((run) => run.outcome === "running"),
    ) &&
    CLUSTER_POLL,
  retryOnMount: false,
})

/** Every project as the backups hold it. */
export const backupProjectsQuery = queryOptions({
  queryKey: ["cluster", "backups", "projects"],
  queryFn: async ({ signal }) => await zeabur.listClusterBackupProjects({ signal }),
  refetchOnWindowFocus: "always",
  refetchInterval: (query) => !!query.state.data?.running && 60_000,
})

export const clusterBackupsPlanQuery = (request: Schemas.BackupsPlanRequest) =>
  queryOptions({
    queryKey: ["cluster-backups-plan", request],
    queryFn: async ({ signal }) => await zeabur.planClusterBackups(request, { signal }),
    ...reviewOnce,
  })

/** The projects only the backups still hold; reading them downloads from the location. */
export const deletedBackupProjectsQuery = queryOptions({
  queryKey: ["cluster", "backups", "deleted-projects"],
  queryFn: async ({ signal }) => await zeabur.listDeletedBackupProjects({ signal }),
  retry: false,
  staleTime: 60_000,
})

/** The projects one backup of the history can bring back. */
export const backupHoldsQuery = (backup: string) =>
  queryOptions({
    queryKey: ["cluster", "backups", "holds", backup],
    queryFn: async ({ signal }) => await zeabur.listProjectsOfClusterBackup(backup, { signal }),
    retry: false,
    staleTime: 60_000,
  })

export async function applyClusterBackups(body: Schemas.BackupsApply) {
  return await zeabur.applyClusterBackups(body)
}

export const s3DestinationsQuery = queryOptions({
  queryKey: ["cluster", "s3-destinations"],
  queryFn: async ({ signal }) => await zeabur.getS3Destinations({ signal }),
  retryOnMount: false,
})

/** What a change to the S3 destinations writes; writes nothing. */
export const s3DestinationsPlanQuery = (request: Schemas.S3DestinationsPlanRequest) =>
  queryOptions({
    queryKey: ["s3-destinations-plan", request],
    queryFn: async ({ signal }) => await zeabur.planS3Destinations(request, { signal }),
    ...reviewOnce,
  })

export const backupsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "backups"],
    queryFn: async ({ signal }) => await zeabur.getProjectBackups(project, { signal }),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.coverage.some((c) => c.points.some((run) => run.outcome === "running")),
      ),
  })
