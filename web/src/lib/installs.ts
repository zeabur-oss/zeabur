// The component installs and removals this tab starts. Each is one write, the component's Job:
// the cluster runs it and the page reads its progress. A refused write stays here, outside the
// dialog, until the person has seen why.
import type { Schemas } from "@/api/client"
import { componentJobsQuery, queryClient } from "@/api/queries"
import { applyComponent } from "@/api/zeabur"
import { store } from "@/lib/stores"

export interface Install {
  id: string
  name: string
  action: Schemas.ComponentAction
  values: Schemas.ComponentRequestValues
  /** The fields Zeabur takes over from other tools, as the person reviewed them. */
  takeOver: Schemas.TakeOver[]
  /** Runs the component's Job with `--force-conflicts`, so it takes over the fields its last run
   * found other tools own. */
  forceConflicts?: boolean
  running: boolean
  error?: Error
}

export const installs = store<Install[]>([])

export const installOf = (list: Install[], id: string) => list.find((i) => i.id === id)

const update = (id: string, change: Partial<Install>) =>
  installs.set(installs.get().map((i) => (i.id === id ? { ...i, ...change } : i)))

/** Writes the component's Job. One run per component; starting it again replaces the last. */
export function startInstall(
  job: Pick<Install, "id" | "name" | "action" | "values" | "takeOver" | "forceConflicts">,
  catalogVersion: string,
) {
  const current = installOf(installs.get(), job.id)
  if (current?.running) return
  installs.set([...installs.get().filter((i) => i.id !== job.id), { ...job, running: true }])
  void run(job, catalogVersion)
}

async function run(
  job: Pick<Install, "id" | "action" | "values" | "takeOver" | "forceConflicts">,
  catalogVersion: string,
) {
  try {
    await applyComponent(job.id, {
      action: job.action,
      catalogVersion,
      values: job.values,
      takeOver: job.takeOver,
      forceConflicts: job.forceConflicts,
    })
    // The component's Job goes on without this tab; its progress replaces the install's.
    installs.set(installs.get().filter((i) => i.id !== job.id))
    void queryClient.invalidateQueries({ queryKey: componentJobsQuery.queryKey })
  } catch (error) {
    update(job.id, {
      running: false,
      error: error instanceof Error ? error : new Error(String(error)),
    })
  }
}

/** When this tab opened: a Job that ended before then is not shown. */
export const openedAt = Date.now()

/** The component Jobs the person closed after they ended, by run. */
export const closedJobs = store<ReadonlySet<string>>(new Set())

export const closeJob = (key: string) => closedJobs.set(new Set([...closedJobs.get(), key]))

/** Forgets an install that no longer runs, once the person has seen how it ended. */
export function dismissInstall(id: string) {
  if (installOf(installs.get(), id)?.running) return
  installs.set(installs.get().filter((i) => i.id !== id))
}
