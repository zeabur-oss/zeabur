import { createRoute, lazyRouteComponent } from "@tanstack/react-router"

import { projectChangesQuery } from "@/api/queries/projects"
import { ensure, load, loadProject } from "@/routes/load"
import { rootRoute } from "@/routes/root"
import { changesSearch } from "@/routes/search"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/changes",
  validateSearch: changesSearch,
  loaderDeps: ({ search }) => ({ service: search.service }),
  loader: ({ params, deps }) =>
    load(loadProject(params.project), ensure(projectChangesQuery(params.project, deps.service))),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/changes"), "ChangesPage"),
})
