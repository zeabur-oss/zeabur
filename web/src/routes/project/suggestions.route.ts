import { createRoute, lazyRouteComponent } from "@tanstack/react-router"

import { projectGapsQuery } from "@/api/queries/gaps"
import { ensure, load, loadProject } from "@/routes/load"
import { rootRoute } from "@/routes/root"
import { suggestionsSearch } from "@/routes/search"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/suggestions",
  validateSearch: suggestionsSearch,
  loader: ({ params }) =>
    load(loadProject(params.project), ensure(projectGapsQuery(params.project))),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/suggestions"), "SuggestionsPage"),
})
