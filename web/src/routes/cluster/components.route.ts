import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { capabilitiesQuery, clusterQuery, upgradesQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "components",
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery), ensure(capabilitiesQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/components"), "ComponentsPage"),
})
