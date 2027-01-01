import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { reviewOnce, soon, CLUSTER_POLL } from "@/api/query-client"

/** Where alerts go: a project's channels, or the cluster's when `project` is absent. */
export const notificationsQuery = (project?: string) =>
  queryOptions({
    queryKey: project ? ["project", project, "notifications"] : ["cluster", "notifications"],
    queryFn: async ({ signal }) =>
      project
        ? await zeabur.getProjectNotifications(project, { signal })
        : await zeabur.getClusterNotifications({ signal }),
    refetchInterval: CLUSTER_POLL,
    retryOnMount: false,
  })

/** What adding, changing, testing or removing a channel writes, and the token; writes nothing. */
export const notificationsPlanQuery = (
  project: string | undefined,
  request: Schemas.NotificationsPlanRequest,
) =>
  queryOptions({
    queryKey: [...notificationsQuery(project).queryKey, "plan", request],
    queryFn: async ({ signal }) =>
      project
        ? await zeabur.planProjectNotifications(project, request, { signal })
        : await zeabur.planClusterNotifications(request, { signal }),
    ...reviewOnce,
  })

export async function applyNotifications(
  project: string | undefined,
  body: Schemas.NotificationsApply,
) {
  return project
    ? await zeabur.applyProjectNotifications(project, body)
    : await zeabur.applyClusterNotifications(body)
}

export const projectAlertsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "alerts"],
    queryFn: async ({ signal }) => await zeabur.getProjectAlerts(project, { signal }),
    refetchInterval: (query) => soon(query),
  })

export const clusterAlertsQuery = queryOptions({
  queryKey: ["cluster", "alerts"],
  queryFn: async ({ signal }) => await zeabur.getClusterAlerts({ signal }),
  refetchInterval: CLUSTER_POLL,
})
