import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { nodesQuery } from "@/api/queries/nodes"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "/",
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery), ensure(nodesQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/page"), "ClusterPage"),
})
