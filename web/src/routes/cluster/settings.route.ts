import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { gitHubAppQuery } from "@/api/github-app"
import {
  clusterIssuersQuery,
  clusterNameQuery,
  domainsQuery,
  metricsStoreQuery,
  publicAddressesQuery,
  signInSettingQuery,
} from "@/api/queries/settings"
import { notificationsQuery } from "@/api/queries/alerts"
import { whoamiQuery } from "@/api/queries/session"
import { ensure, load } from "@/routes/load"
import { gitHubAppSearch } from "@/routes/search"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "settings",
  // GitHub's answer after making the App, which `/cluster/github-app` passes on.
  validateSearch: gitHubAppSearch,
  loader: () =>
    load(
      ensure(whoamiQuery),
      ensure(clusterNameQuery),
      ensure(signInSettingQuery),
      ensure(domainsQuery),
      ensure(publicAddressesQuery),
      ensure(clusterIssuersQuery),
      ensure(gitHubAppQuery),
      ensure(notificationsQuery()),
      ensure(metricsStoreQuery),
    ),
  component: lazyRouteComponent(() => import("@/routes/cluster/settings"), "ClusterSettingsPage"),
})
