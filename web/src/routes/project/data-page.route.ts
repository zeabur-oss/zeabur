import { createRoute, lazyRouteComponent } from "@tanstack/react-router"

import { backupsQuery, databasesQuery, storageQuery } from "@/api/queries"
import { ensure, load, loadProject } from "@/routes/load"
import { rootRoute } from "@/routes/root"
import { dataSearch } from "@/routes/search"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/data",
  validateSearch: dataSearch,
  loader: ({ params }) =>
    load(
      loadProject(params.project),
      ensure(databasesQuery(params.project)),
      ensure(storageQuery(params.project)),
      ensure(backupsQuery(params.project)),
    ),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/data-page"), "DataPage"),
})
