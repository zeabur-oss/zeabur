import { createRoute, lazyRouteComponent } from "@tanstack/react-router"
import { objectStorageQuery } from "@/api/queries/databases"
import { ensure, load } from "@/routes/load"
import { objectStorageSearch } from "@/routes/search"
import { rootRoute } from "@/routes/root"

export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$project/object-storage/$name",
  validateSearch: objectStorageSearch,
  loader: ({ params }) => load(ensure(objectStorageQuery(params.project))),
  remountDeps: ({ params }) => `${params.project}/${params.name}`,
  component: lazyRouteComponent(() => import("@/routes/object-storage/page"), "ObjectStoragePage"),
})
