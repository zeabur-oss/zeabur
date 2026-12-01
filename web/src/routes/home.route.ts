import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import {
  clusterQuery,
  nodesQuery,
  projectsQuery,
  recentWarningsQuery,
  upgradesQuery,
} from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { projectsSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

// Home: what is running and what is broken across projects. The cluster's machines have their
// own page; one cluster for now, and `/cluster` leaves room for a list of them.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  validateSearch: projectsSearch,
  loader: () =>
    load(
      ensure(projectsQuery),
      ensure(clusterQuery),
      ensure(nodesQuery),
      ensure(upgradesQuery),
      ensure(recentWarningsQuery),
    ),
  component: lazyRouteComponent(() => import("@/routes/home"), "HomePage"),
})
