import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { creatableQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/create/yaml",
  loader: ({ params }) => load(ensure(creatableQuery(params.project))),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/create-yaml"), "CreateYamlPage"),
})
