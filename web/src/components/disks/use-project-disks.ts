import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { databasesQuery } from "@/api/queries/databases"
import { projectQuery } from "@/api/queries/projects"
import { storageQuery, volumesQuery } from "@/api/queries/storage"
import { refusedAmong } from "@/components/refused"
import { listItems, unreadError } from "@/lib/status"
import type { Project } from "@/model/service"
import { projectDisks, type ListedDisk } from "@/model/project-disks"
import { missingReason } from "@/model/volume-use"
import { refusedPlaces } from "@/model/refused-places"

/** Why the use of some disks is not known; nothing while it is still read. */
function usageMissing(volumes: UseQueryResult<Schemas.VolumeUsageList>, disks: ListedDisk[]) {
  const measurable = disks.filter(({ disk }) => !disk.unlimited).map(({ disk }) => disk.fill)
  if (isUnread(volumes)) return measurable.length > 0 ? "failed" : undefined
  return volumes.data && missingReason(volumes.data.volumes, measurable)
}

/** The project's disks, and what of them could not be read. */
export function useProjectDisks(project: string, data: Project, unreadable: Schemas.Status[]) {
  const found = useQuery(projectQuery(project)).data?.disks
  const databases = useQuery(databasesQuery(project))
  const storage = useQuery(storageQuery(project))
  const volumes = useQuery(volumesQuery(project))
  const where = shownData(storage)
  const refused = refusedAmong(unreadable, [...refusedPlaces.services, ...refusedPlaces.claims])
  const unread = [
    ...refused,
    ...(shownData(databases)?.errors ?? []),
    ...[unreadError(where?.claims)].filter((e) => e !== undefined),
  ]
  const complete = unread.length === 0 && !isUnread(databases) && !isUnread(storage)
  const usage = listItems(volumes.data?.volumes) ?? []
  const disks = projectDisks(found ?? [], data.services, where, usage)
  return {
    disks,
    storage: where,
    pending: databases.isPending || storage.isPending,
    complete,
    /** Why the disks or where they are could not be read. */
    refusals: [...unread, ...(where?.errors ?? [])],
    error: unreadWhy(storage) ?? unreadWhy(databases),
    missing: usageMissing(volumes, disks),
  }
}
