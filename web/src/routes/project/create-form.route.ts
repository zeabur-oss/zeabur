import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import {
  clusterQuery,
  creatableQuery,
  nodesQuery,
  projectQuery,
  storageQuery,
  templatesQuery,
} from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/create/$what",
  loader: ({ params: { project } }) =>
    load(
      ensure(creatableQuery(project)),
      ensure(clusterQuery),
      ensure(projectQuery(project)),
      ensure(templatesQuery),
      ensure(nodesQuery),
      ensure(storageQuery(project)),
    ),
  remountDeps: ({ params }) => params,
  component: lazyRouteComponent(() => import("@/routes/project/create-form"), "CreateFormPage"),
})
