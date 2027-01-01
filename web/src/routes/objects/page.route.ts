import { createRoute, lazyRouteComponent, redirect } from "@tanstack/react-router"
import { placementQuery } from "@/api/queries/objects"
import { parseRefKey, sameRef } from "@/lib/objects"
import { objectLink } from "@/lib/place"
import { keyOf } from "@/model/object-map"
import { ensure } from "@/routes/load"
import { objectsSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

// Only an old link without an object needs placement before the page opens.
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/objects",
  validateSearch: objectsSearch,
  beforeLoad: async ({ params: { project }, search }) => {
    if (!search.of || search.object) return
    const root = parseRefKey(search.of)
    if (!root) return
    const placement = await ensure(placementQuery(project)).catch(() => undefined)
    const placed = placement?.objects.find((o) => sameRef(o.object, root))
    const key = placed && keyOf(placed)
    if (key) throw redirect({ ...objectLink(project, key, root), replace: true })
  },
  loader: ({ params }) => {
    ensure(placementQuery(params.project)).catch(() => undefined)
  },
  remountDeps: ({ params }) => params.project,
  component: lazyRouteComponent(() => import("@/routes/objects/page"), "ObjectsPage"),
})
