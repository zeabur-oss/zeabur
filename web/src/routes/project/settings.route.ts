import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { namespaceQuery } from "@/api/queries/projects"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/settings",
  loader: ({ params }) => load(ensure(namespaceQuery(params.project))),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/settings"), "ProjectSettingsPage"),
})
