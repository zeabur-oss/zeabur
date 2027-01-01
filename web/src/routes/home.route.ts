import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { membersQuery } from "@/api/members"
import { clusterBackupsQuery } from "@/api/queries/backups"
import { clusterProblemsQuery } from "@/api/queries/problems"
import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { nodesQuery } from "@/api/queries/nodes"
import { projectsQuery, projectsUsageQuery } from "@/api/queries/projects"
import { queryClient } from "@/api/query-client"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

/** Starts a read without waiting for it; the place on the page that uses it shows a failure. */
const start = (read: Promise<unknown>) => void read.catch(() => undefined)

// Home: what is running and what is broken across projects. The cluster's machines have their
// own page; one cluster for now, and `/cluster` leaves room for a list of them.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  // The page opens with the projects; the rest starts at once and fills its own place.
  loader: () => {
    start(queryClient.query(clusterProblemsQuery))
    start(queryClient.query(clusterQuery))
    start(queryClient.query(nodesQuery))
    start(queryClient.query(upgradesQuery))
    start(queryClient.query(projectsUsageQuery))
    start(queryClient.query(clusterBackupsQuery))
    start(queryClient.query(membersQuery))
    return load(ensure(projectsQuery))
  },
  component: lazyRouteComponent(() => import("@/routes/home"), "HomePage"),
})
