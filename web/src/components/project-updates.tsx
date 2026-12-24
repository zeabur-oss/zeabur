import { useQuery } from "@tanstack/react-query"
import { useEffect, useRef } from "react"

import {
  changedRecently,
  databasesQuery,
  objectStorageQuery,
  projectQuery,
  refreshFollowers,
  soon,
  starting,
} from "@/api/queries"
import { usePageVisible } from "@/lib/page-visible"

/**
 * Keeps an open project page up to date: every few seconds while something in the project is on
 * its way, just after a change made here and while the cluster does not answer in full, else only
 * when the person comes back to the tab.
 */
export function ProjectUpdates({ project }: { project: string }) {
  const recent = () => changedRecently(project)
  // Databases and object stores start before the project has a workload of theirs.
  const databases = useQuery({
    ...databasesQuery(project),
    refetchInterval: ({ state }) =>
      soon(state, recent() || starting(state.data?.items), state.data?.errors),
  }).data
  const stores = useQuery({
    ...objectStorageQuery(project),
    refetchInterval: ({ state }) =>
      soon(state, recent() || starting(state.data?.items), state.data?.errors),
  }).data
  const started = starting(databases?.items) || starting(stores?.items)
  const document = useQuery({
    ...projectQuery(project),
    select: undefined,
    refetchOnWindowFocus: "always",
    refetchInterval: ({ state }) =>
      soon(state, recent() || started || state.data?.inProgress, state.data?.errors),
  }).data
  const visible = usePageVisible()

  // Each answer is the same object as long as every read says the same.
  const last = useRef({ document, databases, stores, visible })
  useEffect(() => {
    const before = last.current
    last.current = { document, databases, stores, visible }
    const back = visible && !before.visible
    if (back || (before.document && before.document !== document))
      void refreshFollowers(project, false)
    else if (
      (before.databases && before.databases !== databases) ||
      (before.stores && before.stores !== stores)
    )
      void refreshFollowers(project, true)
  }, [project, document, databases, stores, visible])
  return null
}
