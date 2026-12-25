import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { databasesQuery, projectQuery, storageQuery, volumesQuery } from "@/api/queries"
import { refusedAmong } from "@/components/refused"
import { listItems, unreadError } from "@/lib/status"
import type { Project } from "@/model/service"
import { projectDisks } from "@/model/project-disks"
import { missingReason } from "@/model/volume-use"
import { refusedPlaces } from "@/routes/project/data"

/** The project's disks, and what of them could not be read. `data` is without the workloads of
 * databases. */
export function useProjectDisks(project: string, data: Project, unreadable: Schemas.Status[]) {
  const whole = useQuery(projectQuery(project)).data
  const databases = useQuery(databasesQuery(project))
  const storage = useQuery(storageQuery(project))
  const volumes = useQuery(volumesQuery(project))
  const refused = refusedAmong(unreadable, [...refusedPlaces.services, ...refusedPlaces.claims])
  const unread = [
    ...refused,
    ...(databases.data?.errors ?? []),
    ...[unreadError(storage.data?.claims)].filter((e) => e !== undefined),
  ]
  const complete = unread.length === 0 && !databases.isError && !storage.isError
  const disks = projectDisks({
    project: data,
    whole: whole ?? data,
    storage: storage.data,
    databases: databases.data?.items ?? [],
    usage: listItems(volumes.data?.volumes) ?? [],
    complete,
  })
  const measurable = disks.filter(({ disk }) => !disk.unlimited).map(({ disk }) => disk.fill)
  return {
    disks,
    storage: storage.data,
    pending: databases.isPending || storage.isPending,
    complete,
    /** Why the disks or where they are could not be read. */
    refusals: [...unread, ...(storage.data?.errors ?? [])],
    error: storage.error ?? databases.error,
    missing: volumes.data && missingReason(volumes.data.volumes, measurable),
  }
}
