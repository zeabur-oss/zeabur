import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { rootRoute } from "@/routes/root"

// What each problem type means: its `type` URI is this page (RFC 9457, section 3.1.1).
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/problems/$kind",
  component: lazyRouteComponent(() => import("@/routes/problem"), "ProblemPage"),
})
