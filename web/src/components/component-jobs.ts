// The component Jobs the page shows, read for the floating progress and the install dialog.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { componentJobsQuery } from "@/api/queries"
import { usePages } from "@/components/gate"
import { closedJobs, openedAt } from "@/lib/installs"
import { shownJobs } from "@/model/component-jobs"

/** The component Jobs that run, and those that ended while this tab was open and that the person
 * has not closed. Read only by those who may open the Components page. */
export function useComponentJobs(): Schemas.ComponentJob[] {
  const allowed = usePages(["components"]).open
  const jobs = useQuery({ ...componentJobsQuery, enabled: allowed })
  const closed = closedJobs.useValue()
  return shownJobs(jobs.data?.items ?? [], openedAt, closed)
}
