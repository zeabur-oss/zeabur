import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { placementQuery } from "@/api/queries"
import { ensure } from "@/routes/load"
import { objectsSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

// Placing the objects reads every kind the person may list, so the loader starts the read and does
// not wait for it: the page shows its own loading state, and reads only while it is open.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/objects",
  validateSearch: objectsSearch,
  loader: ({ params }) => {
    ensure(placementQuery(params.project)).catch(() => undefined)
  },
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/objects/page"), "ObjectsPage"),
})
