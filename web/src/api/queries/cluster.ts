import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { CLUSTER_POLL } from "@/api/query-client"

export const clusterUsageQuery = queryOptions({
  queryKey: ["cluster", "usage"],
  queryFn: async ({ signal }) => await zeabur.getClusterUsage({ signal }),
  refetchInterval: CLUSTER_POLL,
  retryOnMount: false,
})

export const clusterHealthQuery = queryOptions({
  queryKey: ["cluster", "health"],
  queryFn: async ({ signal }) => await zeabur.getClusterHealth({ signal }),
  refetchInterval: CLUSTER_POLL,
  retryOnMount: false,
})

export const upgradesQuery = queryOptions({
  queryKey: ["cluster", "upgrades"],
  queryFn: async ({ signal }) => await zeabur.getUpgrades({ signal }),
  staleTime: 5 * 60_000,
  retryOnMount: false,
})

/** How often an open page reads the running version again, so an upgrade or a changed
 * `updateCheck` reaches it without a reload. */
export const ZEABUR_EVERY = 60 * 60_000

export const zeaburQuery = queryOptions({
  queryKey: ["cluster", "zeabur"],
  queryFn: async ({ signal }) => await zeabur.getZeabur({ signal }),
  staleTime: ZEABUR_EVERY,
  refetchInterval: ZEABUR_EVERY,
  retryOnMount: false,
})

/** How often a page left open asks whether a newer Zeabur is out. */
const UPGRADE_EVERY = 60 * 60_000

/** Whether a newer Zeabur is out. A page asks the server when it opens, and again every hour
 * while it stays open. The server asks GitHub at most once an hour. */
export const upgradeQuery = (enabled: boolean) =>
  queryOptions({
    queryKey: ["cluster", "zeabur", "upgrade"],
    queryFn: ({ signal }) => zeabur.getZeaburUpgrade({ signal }),
    enabled,
    staleTime: UPGRADE_EVERY,
    refetchInterval: UPGRADE_EVERY,
    retry: false,
  })

export const clusterQuery = queryOptions({
  queryKey: ["cluster"],
  queryFn: async ({ signal }) => await zeabur.getCluster({ signal }),
  staleTime: 60_000,
  // The banner waits on this read; when the cluster is away it polls every 15 s anyway.
  retry: 1,
  retryOnMount: false,
})

export const capabilitiesQuery = queryOptions({
  queryKey: ["cluster", "capabilities"],
  queryFn: async ({ signal }) => await zeabur.listCapabilities({ signal }),
  staleTime: 60_000,
  retryOnMount: false,
})

/** The role to ask an administrator for so a cluster page may list what it reads. `warning` opens
 * the YAML as comments when the role reads Secrets. */
export const clusterRoleQuery = (role: Schemas.ClusterRole, warning: string) =>
  queryOptions({
    queryKey: ["cluster", "role", role, warning],
    queryFn: async ({ signal }) =>
      await zeabur.getClusterRoleRequest(role, { warning }, { signal }),
    staleTime: Infinity,
  })
