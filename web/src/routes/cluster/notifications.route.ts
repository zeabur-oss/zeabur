import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterQuery, notificationsQuery, upgradesQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "notifications",
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery), ensure(notificationsQuery())),
  component: lazyRouteComponent(
    () => import("@/routes/cluster/notifications"),
    "NotificationsPage",
  ),
})
