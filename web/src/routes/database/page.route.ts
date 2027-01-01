import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { databaseBackupsQuery } from "@/api/queries/databases"
import { ensure, load } from "@/routes/load"
import { databaseSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/databases/$engine/$name",
  validateSearch: databaseSearch,
  loader: ({ params }) => load(ensure(databaseBackupsQuery(params.project))),
  remountDeps: ({ params }) => `${params.project}/${params.engine}/${params.name}`,
  component: lazyRouteComponent(() => import("@/routes/database/page"), "DatabasePage"),
})
