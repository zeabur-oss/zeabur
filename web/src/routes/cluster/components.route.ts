import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { capabilitiesQuery, clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"
import { componentsSearch } from "@/routes/search"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "components",
  validateSearch: componentsSearch,
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery), ensure(capabilitiesQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/components"), "ComponentsPage"),
})
