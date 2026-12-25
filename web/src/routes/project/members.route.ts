import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { membersQuery } from "@/api/members"
import { ensure, load } from "@/routes/load"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/settings/members",
  loader: () => load(ensure(membersQuery)),
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/members"), "ProjectMembersPage"),
})
