import { createRoute, lazyRouteComponent, redirect } from "@tanstack/react-router"
import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { ensure, load } from "@/routes/load"
import { gitHubAppContinueSearch, gitHubAppSearch } from "@/routes/search"
import { route as layout } from "@/routes/cluster/layout.route"

/** Where GitHub sends the browser back after making the App. The App is part of the cluster's
 * settings page, which reads GitHub's answer. */
export const route = createRoute({
  getParentRoute: () => layout,
  path: "github-app",
  validateSearch: gitHubAppSearch,
  beforeLoad: ({ search }) => {
    throw redirect({ to: "/cluster/settings", search, hash: "github-app", replace: true })
  },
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
