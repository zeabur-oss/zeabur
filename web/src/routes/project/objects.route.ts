import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { objectsQuery } from "@/api/queries"
import { ensure } from "@/routes/load"
import { objectsSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

// Objects reads a dozen or so kinds when it opens and more on demand, so its loader starts the
// first read without waiting for it: the page shows its own loading state, and reads only while
// it is open.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/objects",
  validateSearch: objectsSearch,
  loader: ({ params }) => {
    ensure(objectsQuery(params.project)).catch(() => undefined)
  },
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/project/objects"), "ObjectsPage"),
})
