import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { projectsQuery, projectsUsageQuery } from "@/api/queries/projects"
import { ensure, load } from "@/routes/load"
import { projectsSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects",
  validateSearch: projectsSearch,
  loader: () => {
    // Asked for with the list, but the page does not wait for it: metrics-server can be slow.
    void load(ensure(projectsUsageQuery))
    return load(ensure(projectsQuery))
  },
  component: lazyRouteComponent(() => import("@/routes/projects"), "ProjectsPage"),
})
