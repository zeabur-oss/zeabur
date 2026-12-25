import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"

export interface PlacedResource {
  group: string
  resource: string
}

/** The servers a service may use. Free memory is what it was when the page opened; the scheduler
 * decides with what there is then. */
export const serviceServersQuery = (
  project: string,
  { group, resource }: PlacedResource,
  name: string,
) =>
  queryOptions({
    queryKey: ["project", project, "servers", group, resource, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceServers(project, `${resource}.${group}`, name, { signal }),
    staleTime: 60_000,
    retry: false,
  })
