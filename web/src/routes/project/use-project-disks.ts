import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { databasesQuery, projectQuery, storageQuery, volumesQuery } from "@/api/queries"
import { refusedAmong } from "@/components/refused"
import { listItems, unreadError } from "@/lib/status"
import type { Project } from "@/model/service"
import type { ProjectStorage } from "@/model/storage"
import { projectDisks } from "@/model/project-disks"
import { missingReason } from "@/model/volume-use"
import { refusedPlaces } from "@/routes/project/data"

type Read<T> = Pick<UseQueryResult<T>, "data" | "error" | "isLoadingError" | "isPending">

export interface DiskReads {
  /** Without the workloads of databases. */
  data: Pick<Project, "services" | "resources">
  /** The whole project; `data` while it is not read. */
  whole: Pick<Project, "services" | "resources">
  unreadable: readonly Schemas.Status[]
  databases: Read<Schemas.ProjectDatabases>
  storage: Read<ProjectStorage>
  volumes: Read<Schemas.VolumeUsageList>
}

/** The disks of one project or namespace from its reads, and what of them could not be read. */
export function readDisks({ data, whole, unreadable, databases, storage, volumes }: DiskReads) {
  const where = shownData(storage)
  const refused = refusedAmong(unreadable, [...refusedPlaces.services, ...refusedPlaces.claims])
  const unread = [
    ...refused,
    ...(shownData(databases)?.errors ?? []),
    ...[unreadError(where?.claims)].filter((e) => e !== undefined),
  ]
  const complete = unread.length === 0 && !isUnread(databases) && !isUnread(storage)
  const disks = projectDisks({
    project: data,
    whole,
    storage: where,
    databases: shownData(databases)?.items ?? [],
    usage: listItems(volumes.data?.volumes) ?? [],
    complete,
  })
  const measurable = disks.filter(({ disk }) => !disk.unlimited).map(({ disk }) => disk.fill)
  return {
    disks,
    storage: where,
    pending: databases.isPending || storage.isPending,
    complete,
    /** Why the disks or where they are could not be read. */
    refusals: [...unread, ...(where?.errors ?? [])],
    error: unreadWhy(storage) ?? unreadWhy(databases),
    missing: volumes.data && missingReason(volumes.data.volumes, measurable),
  }
}

/** The project's disks. `data` is without the workloads of databases. */
export function useProjectDisks(project: string, data: Project, unreadable: Schemas.Status[]) {
  const whole = useQuery(projectQuery(project)).data
  const databases = useQuery(databasesQuery(project))
  const storage = useQuery(storageQuery(project))
  const volumes = useQuery(volumesQuery(project))
  return readDisks({ data, whole: whole ?? data, unreadable, databases, storage, volumes })
}
