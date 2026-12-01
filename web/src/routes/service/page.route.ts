import { createRoute, lazyRouteComponent, redirect } from "@tanstack/react-router"
import { clusterQuery, rolloutQuery } from "@/api/queries"
import { canonicalKind, isTask } from "@/model/service"
import { ensure, load, loadProject } from "@/routes/load"
import { serviceSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/services/$kind/$name",
  validateSearch: serviceSearch,
  // `deployment/worker`, as kubectl prints it, opens `Deployment/worker`.
  beforeLoad: ({ params, search, location }) => {
    const kind = canonicalKind(params.kind)
    if (kind !== params.kind)
      throw redirect({
        to: "/projects/$project/services/$kind/$name",
        params: { ...params, kind },
        search,
        hash: location.hash,
        replace: true,
      })
  },
  // The rollout and the cluster's name are in the status at the top, so they are read first.
  loader: ({ params }) =>
    load(
      loadProject(params.project),
      ensure(clusterQuery),
      ...(isTask(params.kind)
        ? []
        : [ensure(rolloutQuery(params.project, params.kind, params.name))]),
    ),
  remountDeps: ({ params }) => `${params.project}/${params.kind}/${params.name}`,
  component: lazyRouteComponent(() => import("@/routes/service/page"), "ServicePage"),
})
