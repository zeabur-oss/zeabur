import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterQuery, clusterWarningsQuery, nodesQuery, upgradesQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "/",
  loader: () =>
    load(
      ensure(clusterQuery),
      ensure(upgradesQuery),
      ensure(nodesQuery),
      ensure(clusterWarningsQuery),
    ),
  component: lazyRouteComponent(() => import("@/routes/cluster/page"), "ClusterPage"),
})
