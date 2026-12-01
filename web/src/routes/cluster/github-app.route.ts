import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterQuery, upgradesQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { gitHubAppContinueSearch, gitHubAppSearch } from "@/routes/search"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "github-app",
  validateSearch: gitHubAppSearch,
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/github-app"), "GitHubAppPage"),
})

export const continueRoute = createRoute({
  getParentRoute: () => layout,
  path: "github-app/continue",
  validateSearch: gitHubAppContinueSearch,
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery)),
  component: lazyRouteComponent(
    () => import("@/routes/cluster/github-app"),
    "GitHubAppContinuePage",
  ),
})
