import { useQuery } from "@tanstack/react-query"
import { useEffect, useRef } from "react"

import { isUnreachable, type Schemas } from "@/api/client"
import {
  changedRecently,
  databasesQuery,
  objectStorageQuery,
  POLL,
  projectQuery,
  refreshFollowers,
} from "@/api/queries"
import { usePageVisible } from "@/lib/page-visible"

interface Read {
  errors: Schemas.Status[]
}

/** Part of it got no answer, as opposed to a refusal: the next read may say what this one cannot. */
const partlyFailed = (read?: Read) => read?.errors.some((error) => error.code >= 500) ?? false

const starting = (list?: Read & { items: { status: { health: Schemas.Health } }[] }) =>
  list?.items.some((item) => item.status.health === "progress") || partlyFailed(list)

/**
 * Keeps an open project page up to date: every few seconds while something in the project is on
 * its way, just after a change made here and while the cluster does not answer in full, else only when the
 * person comes back to the tab.
 */
export function ProjectUpdates({ project }: { project: string }) {
  const every = (moves?: boolean) => (moves || changedRecently(project) ? POLL : false)
  // Databases and object stores start before the project has a workload of theirs.
  const databases = useQuery({
    ...databasesQuery(project),
    refetchInterval: ({ state }) => every(starting(state.data)),
  }).data
  const stores = useQuery({
    ...objectStorageQuery(project),
    refetchInterval: ({ state }) => every(starting(state.data)),
  }).data
  const started = starting(databases) || starting(stores)
  const document = useQuery({
    ...projectQuery(project),
    select: undefined,
    refetchOnWindowFocus: true,
    refetchInterval: ({ state }) =>
      every(
        started || state.data?.inProgress || partlyFailed(state.data) || isUnreachable(state.error),
      ),
  }).data
  const visible = usePageVisible()

  // Each answer is the same object as long as every read says the same.
  const last = useRef({ document, databases, stores, visible })
  useEffect(() => {
    const before = last.current
    last.current = { document, databases, stores, visible }
    const moved =
      (before.document && before.document !== document) ||
      (before.databases && before.databases !== databases) ||
      (before.stores && before.stores !== stores)
    if (moved || (visible && !before.visible)) void refreshFollowers(project)
  }, [project, document, databases, stores, visible])
  return null
}
