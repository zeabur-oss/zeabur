// The kubectl terminal for the whole cluster (`/api/v1/cluster/tools`), for cluster administrators.
import { queryOptions } from "@tanstack/react-query"

import { isStatus, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { CLUSTER_POLL, refresh, reviewOnce } from "@/api/query-client"

export type ClusterToolsPlan = Schemas.ClusterToolsPlan

export const clusterToolsQuery = queryOptions({
  queryKey: ["cluster", "tools"],
  queryFn: async ({ signal }) => await zeabur.getClusterTools({ signal }),
  refetchInterval: CLUSTER_POLL,
  retry: false,
})

export function refreshClusterTools() {
  void refresh(clusterToolsQuery)
}

/** Writes nothing. */
export const clusterToolsPlanQuery = queryOptions({
  queryKey: ["cluster-tools-plan"],
  queryFn: async ({ signal }) => await zeabur.planClusterTools({ signal }),
  ...reviewOnce,
})

/** Works the plan out again from the request, so it takes nothing from the reviewed one. */
export async function applyClusterTools() {
  return await zeabur.applyClusterTools()
}

export async function deleteClusterTools(name: string) {
  try {
    await zeabur.deleteClusterTools(name)
  } catch (error) {
    // Already gone: deleted once its terminals closed, or at its deadline.
    if (!isStatus(error, 404)) throw error
  }
}
