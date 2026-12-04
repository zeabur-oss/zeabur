import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import {
  capabilitiesQuery,
  clusterIncidentsQuery,
  clusterQuery,
  nodesQuery,
  projectsQuery,
  queryClient,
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
  // The page opens with the projects; the rest starts at once and fills its own place.
  loader: () => {
    void queryClient.prefetchQuery(clusterIncidentsQuery)
    void queryClient.prefetchQuery(clusterQuery)
    void queryClient.prefetchQuery(nodesQuery)
    void queryClient.prefetchQuery(upgradesQuery)
    void queryClient.prefetchQuery(capabilitiesQuery)
    void queryClient.prefetchQuery(recentWarningsQuery)
    return load(ensure(projectsQuery))
  },
  component: lazyRouteComponent(() => import("@/routes/home"), "HomePage"),
})
