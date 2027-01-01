import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { reviewOnce, refresh, CLUSTER_POLL } from "@/api/query-client"
import { clusterGapsQuery } from "@/api/queries/gaps"

export const nodesQuery = queryOptions({
  queryKey: ["cluster", "nodes"],
  queryFn: async ({ signal }) => await zeabur.listNodes({ signal }),
  refetchInterval: CLUSTER_POLL,
  // Home and Cluster wait on these reads while they are pending; a refused read retried on every
  // mount would unmount the section that mounted it, again and again. The poll still retries.
  retryOnMount: false,
})

/** Reads the servers again, and the suggestions that count them. */
export const refreshNodes = () =>
  Promise.all([refresh(nodesQuery), refresh(clusterGapsQuery, true)])

/** What stopping or resuming scheduling does to a node; writes nothing. */
export const nodeMaintenancePlanQuery = (node: string, action: Schemas.NodeAction) =>
  queryOptions({
    queryKey: ["node-maintenance-plan", node, action],
    queryFn: async ({ signal }) => await zeabur.planNodeMaintenance(node, { action }, { signal }),
    ...reviewOnce,
  })

/** What is on `node`, and during its maintenance what waits for a server. */
export const nodeDrainQuery = (node: string) =>
  queryOptions({
    queryKey: ["cluster", "node-drain", node],
    queryFn: async ({ signal }) => await zeabur.getNodeDrain(node, { signal }),
    refetchInterval: CLUSTER_POLL,
  })

export async function applyNodeMaintenance(node: string, body: Schemas.MaintenanceApply) {
  return await zeabur.applyNodeMaintenance(node, body)
}
