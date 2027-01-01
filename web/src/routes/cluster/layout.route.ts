import { createRoute, Outlet } from "@tanstack/react-router"

import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

// Every cluster page shows the cluster's name and version and its upgrade badge.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/cluster",
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery)),
  component: Outlet,
})
