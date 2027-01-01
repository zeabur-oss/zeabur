import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterBackupsQuery } from "@/api/queries/backups"
import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "backups",
  loader: () => load(ensure(clusterQuery), ensure(upgradesQuery), ensure(clusterBackupsQuery)),
  component: lazyRouteComponent(() => import("@/routes/cluster/backups"), "BackupsPage"),
})
