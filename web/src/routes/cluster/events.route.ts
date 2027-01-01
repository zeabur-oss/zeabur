import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { clusterEventsQuery } from "@/api/queries/events"
import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { ensure, load } from "@/routes/load"
import { route as layout } from "@/routes/cluster/layout.route"
import { clusterEventsSearch } from "@/routes/search"

export const route = createRoute({
  getParentRoute: () => layout,
  path: "events",
  validateSearch: clusterEventsSearch,
  // Not a loader dependency: a filter then shows at once instead of after its answer.
  loader: ({ location }) =>
    load(
      ensure(clusterQuery),
      ensure(upgradesQuery),
      ensure(clusterEventsQuery(clusterEventsSearch.parse(location.search))),
    ),
  component: lazyRouteComponent(() => import("@/routes/cluster/events"), "EventsPage"),
})
