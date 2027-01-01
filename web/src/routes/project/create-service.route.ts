import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { creatableQuery } from "@/api/queries/objects"
import { templatesQuery } from "@/api/queries/create"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/create",
  loader: ({ params }) => load(ensure(creatableQuery(params.project)), ensure(templatesQuery)),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(
    () => import("@/routes/project/create-service"),
    "CreateServicePage",
  ),
})
