import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { projectGapsQuery, projectIncidentsQuery } from "@/api/queries"
import { ensure, load, loadProject } from "@/routes/load"
import { projectSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project",
  validateSearch: projectSearch,
  // Incidents and suggestions are slow to read, so the loader starts them and waits only for the
  // project. The suggestions keep their place in the header; an incident adds a row when it arrives.
  loader: ({ params }) => {
    ensure(projectIncidentsQuery(params.project)).catch(() => undefined)
    ensure(projectGapsQuery(params.project)).catch(() => undefined)
    return load(loadProject(params.project))
  },
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/page"), "ProjectPage"),
})
