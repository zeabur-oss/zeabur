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

/** Starts a read without waiting for it; the place on the page that uses it shows a failure. */
const start = (read: Promise<unknown>) => void read.catch(() => undefined)

// Home: what is running and what is broken across projects. The cluster's machines have their
// own page; one cluster for now, and `/cluster` leaves room for a list of them.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  validateSearch: projectsSearch,
  // The page opens with the projects; the rest starts at once and fills its own place.
  loader: () => {
    start(queryClient.query(clusterIncidentsQuery))
    start(queryClient.query(clusterQuery))
    start(queryClient.query(nodesQuery))
    start(queryClient.query(upgradesQuery))
    start(queryClient.query(capabilitiesQuery))
    start(queryClient.query(recentWarningsQuery))
    return load(ensure(projectsQuery))
  },
  component: lazyRouteComponent(() => import("@/routes/home"), "HomePage"),
})
