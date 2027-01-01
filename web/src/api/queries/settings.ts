import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"

export const clusterIssuersQuery = queryOptions({
  queryKey: ["cluster", "issuers"],
  queryFn: async ({ signal }) => await zeabur.getClusterIssuers({ signal }),
  retryOnMount: false,
})

export const clusterNameQuery = queryOptions({
  queryKey: ["settings", "cluster-name"],
  queryFn: async ({ signal }) => await zeabur.getClusterName({ signal }),
})

export const domainsQuery = queryOptions({
  queryKey: ["settings", "domains"],
  queryFn: async ({ signal }) => await zeabur.getDomains({ signal }),
})

export const publicAddressesQuery = queryOptions({
  queryKey: ["settings", "public-addresses"],
  queryFn: async ({ signal }) => await zeabur.getPublicAddresses({ signal }),
})

export const signInSettingQuery = queryOptions({
  queryKey: ["settings", "sign-in"],
  queryFn: async ({ signal }) => await zeabur.getSignInSetting({ signal }),
})

export const metricsStoreQuery = queryOptions({
  queryKey: ["settings", "metrics-store"],
  queryFn: async ({ signal }) => await zeabur.getMetricsStore({ signal }),
})

/** Applies the reviewed writes of a cluster setting. */
export async function applySetting(
  setting: Schemas.ClusterSetting,
  { writes }: { writes: Schemas.ClusterWrite[] },
) {
  return await zeabur.applyClusterSetting({ setting, writes })
}
