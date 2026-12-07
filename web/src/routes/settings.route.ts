import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
  component: lazyRouteComponent(() => import("@/routes/settings"), "SettingsPage"),
})
