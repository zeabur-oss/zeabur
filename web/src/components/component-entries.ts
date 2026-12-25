// The components of the cluster as the components page and the component drawer show them.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery, componentHealthQuery } from "@/api/queries"
import { useI18n } from "@/i18n"
import { installs } from "@/lib/installs"
import { entriesOf, type Job } from "@/model/component-list"

/** The installs and removals of this tab, without the ones that ended well. */
const useJobs = (): ReadonlyMap<string, Job> =>
  new Map(
    installs
      .useValue()
      .filter((i) => i.running || !i.plan?.done)
      .map((i) => [i.id, { action: i.action, state: i.running ? "running" : "stopped" }]),
  )

/** Every component with its state. `entries` is absent until the capabilities are read; `unread`
 * says that nothing tells which components serve. */
export function useComponentEntries() {
  const capabilities = useQuery(capabilitiesQuery)
  const health = useQuery(componentHealthQuery)
  const jobs = useJobs()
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
