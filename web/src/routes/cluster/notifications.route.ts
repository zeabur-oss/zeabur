import { createRoute, redirect } from "@tanstack/react-router"
import { route as layout } from "@/routes/cluster/layout.route"

/** Notifications are part of the cluster's settings page now. */
export const route = createRoute({
  getParentRoute: () => layout,
  path: "notifications",
  beforeLoad: () => {
    throw redirect({ to: "/cluster/settings", hash: "cluster-notifications", replace: true })
  },
})
