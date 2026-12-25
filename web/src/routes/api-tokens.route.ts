import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { membersQuery } from "@/api/members"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/members/tokens",
  loader: () => load(ensure(membersQuery)),
  component: lazyRouteComponent(() => import("@/routes/api-tokens"), "ApiTokensPage"),
})
