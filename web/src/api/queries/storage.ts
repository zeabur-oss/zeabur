import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"

/** Every disk of the cluster, whose it is, where and how full. The server reads the whole cluster
 * for it, so it is read when the page opens and when the person comes back to the tab, not on a
 * timer. */
export const clusterDisksQuery = queryOptions({
  queryKey: ["cluster", "disks"],
  queryFn: async ({ signal }) => await zeabur.listClusterDisks({ signal }),
  staleTime: 30_000,
  refetchOnWindowFocus: true,
})

/** The StorageClasses a new volume can use, and what each claim of the project is on. */
export const storageQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "storage"],
    queryFn: async ({ signal }) => await zeabur.getProjectStorage(project, { signal }),
    staleTime: 30_000,
  })

/** How full the project's volumes are; each read asks the kubelets of the nodes they are on. */
export const volumesQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "volumes"],
    queryFn: async ({ signal }) => await zeabur.getVolumeUsage(project, { signal }),
    refetchInterval: 60_000,
  })
