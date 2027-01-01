import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { reviewOnce, CLUSTER_POLL } from "@/api/query-client"

/** Whether the installed components serve. */
export const componentHealthQuery = queryOptions({
  queryKey: ["cluster", "component-health"],
  queryFn: async ({ signal }) => await zeabur.listComponentHealth({ signal }),
  refetchInterval: CLUSTER_POLL,
})

/** What a component installs or removes, step by step. A form asks for it once. */
export const componentPlanQuery = (
  id: string,
  request: Pick<Schemas.ComponentRequest, "action" | "takeOver">,
) =>
  queryOptions({
    queryKey: ["cluster", "component-plan", id, request],
    queryFn: ({ signal }) => zeabur.planComponent(id, request, { signal }),
    ...reviewOnce,
  })

/** What in the projects uses an installed component. */
export const componentUsersQuery = (id: string) =>
  queryOptions({
    queryKey: ["cluster", "component-users", id],
    queryFn: ({ signal }) => zeabur.listComponentUsers(id, { signal }),
    retryOnMount: false,
  })

/** The Zeabur Catalog release Zeabur reads its components from. */
export const catalogQuery = queryOptions({
  queryKey: ["cluster", "catalog"],
  queryFn: async ({ signal }) => await zeabur.getCatalog({ signal }),
  staleTime: 60_000,
})

export const configReloadQuery = queryOptions({
  queryKey: ["cluster", "config-reload"],
  queryFn: async ({ signal }) => await zeabur.getConfigReload({ signal }),
  staleTime: 60_000,
  retryOnMount: false,
})
