import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import {
  databasesQuery,
  eventsQuery,
  projectAlertsQuery,
  projectGapsQuery,
  projectProblemsQuery,
} from "@/api/queries"
import { ensure, load, loadProject } from "@/routes/load"
import { projectSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project",
  validateSearch: projectSearch,
  // Problems and suggestions are slow to read, so the loader starts them and waits only for the
  // project. Asked for together, they share one read of the project; Needs attention adds its rows
  // when they arrive. The databases can take longer too, and join the page the same way.
  loader: ({ params }) => {
    ensure(databasesQuery(params.project)).catch(() => undefined)
    ensure(projectProblemsQuery(params.project)).catch(() => undefined)
    ensure(projectGapsQuery(params.project)).catch(() => undefined)
    ensure(projectAlertsQuery(params.project)).catch(() => undefined)
    return load(loadProject(params.project), ensure(eventsQuery(params.project)))
  },
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/page"), "ProjectPage"),
})
