import { useQuery } from "@tanstack/react-query"
import { useEffect, useRef } from "react"

import { databaseBackupsQuery } from "@/api/queries/databases"
import { projectQuery } from "@/api/queries/projects"
import { pace, refreshFollowers } from "@/api/query-client"
import { useProjectSummary } from "@/lib/project-name"
import { usePageVisible } from "@/lib/page-visible"

/**
 * Keeps an open project page up to date: every few seconds while something in the project is on
 * its way, just after a change made here and while the cluster does not answer in full, else only
 * when the person comes back to the tab.
 */
export function ProjectUpdates({ project }: { project: string }) {
  return useProjectSummary(project)?.deleting ? null : <Updates project={project} />
}

function Updates({ project }: { project: string }) {
  // Its own page reads it again while a backup or restore runs. Here it only tells of a change: the
  // last answer stays after the person leaves that page.
  const databases = useQuery({ ...databaseBackupsQuery(project), enabled: false }).data
  const document = useQuery({
    ...projectQuery(project),
    select: undefined,
    refetchOnWindowFocus: "always",
    refetchInterval: (query) =>
      pace(project, query, query.state.data?.inProgress, [
        ...(query.state.data?.errors ?? []),
        ...(query.state.data?.databases.errors ?? []),
        ...(query.state.data?.objectStorage.errors ?? []),
      ]),
  }).data
  const visible = usePageVisible()

  // Each answer is the same object as long as every read says the same.
  const last = useRef({ document, databases, visible })
  useEffect(() => {
    const before = last.current
    last.current = { document, databases, visible }
    const back = visible && !before.visible
    if (back || (before.document && before.document !== document))
      void refreshFollowers(project, false)
    else if (before.databases && before.databases !== databases)
      void refreshFollowers(project, true)
  }, [project, document, databases, visible])
  return null
}
