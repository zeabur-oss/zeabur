import { isUnreachable } from "@/api/client"
import { eventsQuery, namespaceQuery, projectQuery, queryClient } from "@/api/queries"

// Data. Each route's loader asks TanStack Query for what its page reads, so a page opens with its
// data instead of a loading state (and hovering a link loads it ahead, `defaultPreload`). Query
// owns the cache: the router keeps no copy (`defaultPreloadStaleTime: 0`) and a loader never
// fails on an answer from the cluster. A forbidden or missing project is the page's to show, in
// place, with the rest of the page around it; the loader only waits for it.
//
// State. A page's own state (a revealed Secret, the log filter, the canvas's pan and zoom) belongs
// to one project or service: `remountDeps` gives the page a fresh instance when the project or the
// service changes, so nothing carries over to the next one.

/** A query's data, from the cache when it is there. */
export const ensure: typeof queryClient.query = (options) =>
  queryClient.query({ ...options, staleTime: "static" })

/** Waits for every read, or for the first that finds the cluster away; a failure is left for the
 * page to show. */
export const load = (...reads: Promise<unknown>[]) =>
  new Promise<void>((resolve) => {
    let left = reads.length
    if (left === 0) resolve()
    for (const read of reads)
      read.then(
        () => --left === 0 && resolve(),
        (error: unknown) => (isUnreachable(error) || --left === 0) && resolve(),
      )
  })

/** The project document and its newest events, which every project page reads. */
export const loadProject = (project: string) =>
  load(ensure(projectQuery(project)), ensure(eventsQuery(project)), ensure(namespaceQuery(project)))
