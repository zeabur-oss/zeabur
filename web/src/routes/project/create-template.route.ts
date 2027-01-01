import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterQuery } from "@/api/queries/cluster"
import { creatableQuery } from "@/api/queries/objects"
import { templatesQuery } from "@/api/queries/create"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/create/template/$template",
  loader: ({ params }) =>
    load(ensure(creatableQuery(params.project)), ensure(clusterQuery), ensure(templatesQuery)),
  remountDeps: ({ params }) => params,
  component: lazyRouteComponent(() => import("@/routes/project/create-template"), "TemplatePage"),
})
