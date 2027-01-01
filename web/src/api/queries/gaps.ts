import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { reviewOnce } from "@/api/query-client"

export const projectGapsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "gaps"],
    queryFn: async ({ signal }) => await zeabur.listProjectGaps(project, { signal }),
    staleTime: 60_000,
  })

export const clusterGapsQuery = queryOptions({
  queryKey: ["cluster", "gaps"],
  queryFn: async ({ signal }) => await zeabur.listClusterGaps({ signal }),
  staleTime: 60_000,
})

/** The policy that lets only a store's own components and Zeabur reach it; writes nothing. */
export const storeFencePlanQuery = (name: string) =>
  queryOptions({
    queryKey: [...clusterGapsQuery.queryKey, "fence", name],
    queryFn: async ({ signal }) => await zeabur.planStoreFence(name, { signal }),
    ...reviewOnce,
  })

export async function applyStoreFence(name: string, plan: Schemas.StoreFencePlan) {
  return await zeabur.applyStoreFence(name, { writes: plan.writes })
}

export const buildPermissionsPlanQuery = queryOptions({
  queryKey: [...clusterGapsQuery.queryKey, "build-permissions"],
  queryFn: async ({ signal }) => await zeabur.planBuildPermissions({ signal }),
  ...reviewOnce,
})

export async function applyBuildPermissions(plan: Schemas.BuildPermissionsPlan) {
  return await zeabur.applyBuildPermissions({ writes: plan.writes })
}
