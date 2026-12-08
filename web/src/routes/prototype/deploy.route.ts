// PROTOTYPE (zeabur-oss/zeabur#1567): /prototype/deploy?variant=A|B|C&item=wordpress|cert-manager
import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/prototype/deploy",
  validateSearch: (s: Record<string, unknown>) => ({
    variant: typeof s.variant === "string" ? s.variant : undefined,
    item: typeof s.item === "string" ? s.item : undefined,
  }),
  component: lazyRouteComponent(() => import("@/routes/prototype/deploy"), "DeployPrototype"),
})
