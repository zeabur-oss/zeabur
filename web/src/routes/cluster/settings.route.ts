import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterNameQuery, metricsStoreQuery, signInSettingQuery, whoamiQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "settings",
  loader: () =>
    load(
      ensure(whoamiQuery),
      ensure(clusterNameQuery),
      ensure(signInSettingQuery),
      ensure(metricsStoreQuery),
    ),
  component: lazyRouteComponent(() => import("@/routes/cluster/settings"), "ClusterSettingsPage"),
})
