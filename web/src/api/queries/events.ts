import { keepPreviousData, queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"
import { POLL, soon } from "@/api/query-client"
import { objectLists } from "@/api/queries/objects"

export const eventsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "events"],
    queryFn: async ({ signal }) => await zeabur.listProjectEvents(project, undefined, { signal }),
    refetchInterval: (query) => soon(query),
  })

/** The newest events about `objects` (`Deployment/web`, `Pod/web-1`), the main one first. The server
 * picks them before it cuts the list, so the project's other events take no place. While a replica
 * comes or goes, the events of the same main object stay. */
export const eventsAboutQuery = (project: string, objects: readonly string[]) =>
  queryOptions({
    queryKey: ["project", project, "events", objects],
    queryFn: async ({ signal }) => {
      const reads = objectLists(objects).map((regarding) =>
        zeabur.listProjectEvents(project, { regarding }, { signal }),
      )
      return (await Promise.all(reads)).flatMap((read) => read.items)
    },
    placeholderData: (shown, before) => (before?.queryKey[3][0] === objects[0] ? shown : undefined),
    refetchInterval: (query) => soon(query),
    refetchIntervalInBackground: false,
  })

/** The cluster's events, read when the page opens and when the person asks again. */
export const clusterEventsQuery = ({
  type,
  q,
  ...filters
}: {
  /** Absent: warnings only. */
  type?: "all"
  namespace?: string
  kind?: string
  q?: string
}) => {
  const params = { ...filters, type: type === "all" ? undefined : "warning", text: q, limit: 500 }
  return queryOptions({
    queryKey: ["cluster", "events", params],
    queryFn: async ({ signal }) => await zeabur.listClusterEvents(params, { signal }),
    placeholderData: keepPreviousData,
    retryOnMount: false,
  })
}

/** `kind` is the object's kind (`Deployment`), as events name what they are about. */
export const objectEventsQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    ...eventsAboutQuery(project, [`${kind}/${name}`]),
    refetchInterval: POLL,
  })
