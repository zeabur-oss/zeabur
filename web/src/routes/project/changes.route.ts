import { createRoute, lazyRouteComponent } from "@tanstack/react-router"

import { projectTimelineQuery } from "@/api/queries"
import { ensure, load, loadProject } from "@/routes/load"
import { rootRoute } from "@/routes/root"
import { changesSearch } from "@/routes/search"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/changes",
  validateSearch: changesSearch,
  loader: ({ params }) =>
    load(loadProject(params.project), ensure(projectTimelineQuery(params.project))),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/changes"), "ChangesPage"),
})
