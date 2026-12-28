import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { databasesQuery, projectQuery, storageQuery, volumesQuery } from "@/api/queries"
import { refusedAmong } from "@/components/refused"
import { listItems, unreadError } from "@/lib/status"
import type { Project } from "@/model/service"
import { projectDisks, type ProjectDisk } from "@/model/project-disks"
import { missingReason } from "@/model/volume-use"
import { refusedPlaces } from "@/routes/project/data"

/** Why the use of some disks is not known; nothing while it is still read. */
function usageMissing(volumes: UseQueryResult<Schemas.VolumeUsageList>, disks: ProjectDisk[]) {
  const measurable = disks.filter(({ disk }) => !disk.unlimited).map(({ disk }) => disk.fill)
  if (isUnread(volumes)) return measurable.length > 0 ? "failed" : undefined
  return volumes.data && missingReason(volumes.data.volumes, measurable)
}

/** The project's disks, and what of them could not be read. `data` is without the workloads of
 * databases. */
export function useProjectDisks(project: string, data: Project, unreadable: Schemas.Status[]) {
  const whole = useQuery({ ...projectQuery(project), enabled: false }).data ?? data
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
  const items = shownData(databases)?.items ?? []
  const disks = projectDisks({
    project: data,
    whole,
    storage: where,
    databases: items,
    usage: listItems(volumes.data?.volumes) ?? [],
    complete,
  })
  return {
    disks,
    databases: items,
    storage: where,
    pending: databases.isPending || storage.isPending,
    complete,
    /** Why the disks or where they are could not be read. */
    refusals: [...unread, ...(where?.errors ?? [])],
    error: unreadWhy(storage) ?? unreadWhy(databases),
    missing: usageMissing(volumes, disks),
  }
}
