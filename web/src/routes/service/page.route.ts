import { createRoute, lazyRouteComponent, redirect } from "@tanstack/react-router"
import { clusterQuery, rolloutQuery, traceQuery } from "@/api/queries"
import { serviceServersQuery } from "@/api/service-servers"
import { workloadRef } from "@/lib/objects"
import { objectsLink } from "@/lib/place"
import { canonicalKind, isTask } from "@/model/service"
import { isPlacedKind, placedKinds } from "@/model/service-servers"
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
    // Its YAML is with the other objects that it is made of.
    if (search.mode === "yaml")
      throw redirect({ ...objectsLink(params.project, workloadRef(params)), replace: true })
  },
  // The rollout and the cluster's name are in the status at the top, so they are read first.
  loaderDeps: ({ search }) => ({ overview: !search.tab, settings: search.tab === "settings" }),
  loader: ({ params, deps, preload }) => {
    // Start the trace alongside the project and rollout. DNS must never hold up navigation.
    if (deps.overview && !preload) {
      void load(ensure(traceQuery(params.project, params.kind, params.name)))
    }
    return load(
      loadProject(params.project),
      ensure(clusterQuery),
      ...(isTask(params.kind)
        ? []
        : [ensure(rolloutQuery(params.project, params.kind, params.name))]),
      ...(deps.settings && !preload && isPlacedKind(params.kind)
        ? [ensure(serviceServersQuery(params.project, placedKinds[params.kind], params.name))]
        : []),
    )
  },
  remountDeps: ({ params }) => `${params.project}/${params.kind}/${params.name}`,
  component: lazyRouteComponent(() => import("@/routes/service/page"), "ServicePage"),
})
