import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { connectedAppsQuery } from "@/api/members"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/members/apps",
  loader: () => load(ensure(connectedAppsQuery)),
  component: lazyRouteComponent(() => import("@/routes/connected-apps"), "ConnectedAppsPage"),
})
