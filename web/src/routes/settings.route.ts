import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import {
  capabilitiesQuery,
  clusterNameQuery,
  clusterQuery,
  metricsStoreQuery,
  signInSettingQuery,
  whoamiQuery,
} from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
  loader: () =>
    load(
      ensure(whoamiQuery),
      ensure(capabilitiesQuery),
      ensure(clusterQuery),
      ensure(clusterNameQuery),
      ensure(signInSettingQuery),
      ensure(metricsStoreQuery),
    ),
  component: lazyRouteComponent(() => import("@/routes/settings"), "SettingsPage"),
})
