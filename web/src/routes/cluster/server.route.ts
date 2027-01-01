import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { nodesQuery } from "@/api/queries/nodes"
import { upgradesQuery } from "@/api/queries/cluster"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "servers/$server",
  loader: () => load(ensure(nodesQuery), ensure(upgradesQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/server"), "ServerPage"),
})
