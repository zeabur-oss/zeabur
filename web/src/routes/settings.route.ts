import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { accountQuery } from "@/api/members"
import { whoamiQuery } from "@/api/queries/session"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
  loader: () => load(ensure(accountQuery), ensure(whoamiQuery)),
  component: lazyRouteComponent(() => import("@/routes/settings"), "SettingsPage"),
})
