import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { projectGapsQuery, projectProblemsQuery, projectTimelineQuery } from "@/api/queries"
import { ensure, load, loadProject } from "@/routes/load"
import { projectSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project",
  validateSearch: projectSearch,
  // Problems, activity and suggestions are slow to read, so the loader starts them and waits only
  // for the project. Asked for together, the first three share one read of the project. The
  // suggestions keep their place in the header; the problems add their list when they arrive.
  loader: ({ params }) => {
    ensure(projectProblemsQuery(params.project)).catch(() => undefined)
    ensure(projectTimelineQuery(params.project)).catch(() => undefined)
    ensure(projectGapsQuery(params.project)).catch(() => undefined)
    return load(loadProject(params.project))
  },
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/page"), "ProjectPage"),
})
