import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { projectsQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { projectsSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects",
  validateSearch: projectsSearch,
  loader: () => load(ensure(projectsQuery)),
  component: lazyRouteComponent(() => import("@/routes/projects"), "ProjectsPage"),
})
