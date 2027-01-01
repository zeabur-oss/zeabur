// The components of the cluster as the components page and the component drawer show them.
import { queryOptions, useQueries, useQuery } from "@tanstack/react-query"
import { useEffect } from "react"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries/cluster"
import { componentHealthQuery, componentPlanQuery } from "@/api/queries/components"
import { refresh } from "@/api/query-client"
import { useI18n } from "@/i18n"
import { installs, isRunning, localPlan } from "@/model/installs"
import { entriesOf, type Job } from "@/model/component-list"

export const progressQuery = (id: string) =>
  queryOptions({
    ...componentPlanQuery(id, { action: "install", takeOver: [] }),
    // Reopening the drawer reads again: the cluster may have changed outside this tab.
    staleTime: 0,
    refetchInterval: (query) => {
      return query.state.data?.progress.continues ? 3000 : false
    },
  })

/** Only unfinished Zeabur installations need a plan after a reload. */
function useJobs(updatedAt: number, unfinished: string[] = []) {
  const local = installs.useValue()
  const ids = unfinished.filter((id) => !local.some((i) => i.id === id && isRunning(i)))
  const plans = useQueries({
    queries: ids.map(progressQuery),
  })
  // The capabilities still call these unfinished.
  const done = ids.filter((_, index) => plans[index].data?.progress.verdict === "done").join()
  useEffect(() => {
    if (done) void refresh(capabilitiesQuery)
  }, [done])
  const jobs = new Map<string, Job>()
  for (const [index, plan] of plans.entries()) {
    if (plan.isError) jobs.set(ids[index], "unread")
    else if (plan.data) jobs.set(ids[index], plan.data.progress)
  }
  for (const install of local) {
    const plan = localPlan(install, updatedAt)
    if (plan)
      jobs.set(install.id, install.unread ? "unread" : { ...plan.progress, change: install.change })
  }
  return jobs
}

/** Every component with its state. `entries` is absent until the capabilities are read; `unread`
 * says that nothing tells which components serve. */
export function useComponentEntries() {
  const capabilities = useQuery(capabilitiesQuery)
  const health = useQuery(componentHealthQuery)
  const jobs = useJobs(capabilities.dataUpdatedAt, capabilities.data?.unfinished)
  // A failed read leaves the last answer in `data`, which is no longer known to hold.
  const known = health.isError ? undefined : health.data?.items
  const entries = capabilities.data && entriesOf(capabilities.data.items, known, jobs)
  return { entries, error: capabilities.error, unread: health.isError }
}

/** What Zeabur Catalog says a component is for, in the person's language. */
export function useSummaryOf() {
  const { locale } = useI18n()
  return ({ summary }: Schemas.Component) => summary[locale] ?? summary.en
}
