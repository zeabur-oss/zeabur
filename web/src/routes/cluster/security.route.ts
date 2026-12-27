import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { capabilitiesQuery, clusterQuery, clusterSecurityQuery, upgradesQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "security",
  loader: () =>
    load(
      ensure(clusterQuery),
      ensure(upgradesQuery),
      ensure(clusterSecurityQuery),
      ensure(capabilitiesQuery),
    ),
  component: lazyRouteComponent(() => import("@/routes/cluster/security"), "SecurityPage"),
})
