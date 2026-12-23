import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterIssuersQuery, domainsQuery, publicAddressesQuery } from "@/api/queries"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "domains",
  loader: () =>
    load(ensure(domainsQuery), ensure(publicAddressesQuery), ensure(clusterIssuersQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/domains-page"), "DomainsPage"),
})
