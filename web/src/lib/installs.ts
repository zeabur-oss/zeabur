// The component installs and removals this tab starts. An install with a component Job is one
// write: the cluster runs the Job and the page reads its progress. The rest is applied step by
// step, kept here, outside the dialog, so it goes on while the person moves between pages.
import type { Schemas } from "@/api/client"
import { queryClient } from "@/api/queries"
import { applyComponent } from "@/api/zeabur"
import { store } from "@/lib/stores"

/** How long the tab waits before it asks the server to go on. */
const POLL_MS = 3_000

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
  /** The plan of the last apply. */
  plan?: Schemas.ComponentPlan
  running: boolean
  error?: Error
}

export const installs = store<Install[]>([])

export const installOf = (list: Install[], id: string) => list.find((i) => i.id === id)

const update = (id: string, change: Partial<Install>) =>
  installs.set(installs.get().map((i) => (i.id === id ? { ...i, ...change } : i)))

const stopped = (plan: Schemas.ComponentPlan) =>
  plan.done || [...plan.steps, ...plan.checks].some((s) => s.state === "failed")

/** Writes the install's Job, or applies the next step and asks again every few seconds
 * until the plan is done or a step or health check failed. One run per component; starting it
 * again replaces the last. */
export function startInstall(
  job: Pick<Install, "id" | "name" | "action" | "values" | "takeOver" | "forceConflicts">,
  catalogVersion: string,
) {
  const current = installOf(installs.get(), job.id)
  if (current?.running) return
  installs.set([...installs.get().filter((i) => i.id !== job.id), { ...job, running: true }])
  void run(job, catalogVersion)
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

async function run(
  job: Pick<Install, "id" | "action" | "values" | "takeOver" | "forceConflicts">,
  catalogVersion: string,
) {
  try {
    // Stops early when the install was forgotten.
    while (installOf(installs.get(), job.id)) {
      const request = {
        action: job.action,
        catalogVersion,
        values: job.values,
        takeOver: job.takeOver,
        forceConflicts: job.forceConflicts,
      }
      const { plan } = await applyComponent(job.id, request)
      update(job.id, { plan, error: undefined })
      if (plan.job === "running") {
        // The component's Job goes on without this tab; its progress replaces the install's.
        installs.set(installs.get().filter((i) => i.id !== job.id))
        break
      }
      if (stopped(plan)) break
      catalogVersion = plan.catalogVersion
      await sleep(POLL_MS)
    }
  } catch (error) {
    update(job.id, { error: error instanceof Error ? error : new Error(String(error)) })
  }
  update(job.id, { running: false })
  // A new component can change any page: build requirements, metrics history, templates.
  void queryClient.invalidateQueries()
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

/** Steps written so far and in all, for the indicator. */
export function progressOf(install: Install) {
  const steps = install.plan?.steps ?? []
  return { done: steps.filter((s) => s.state === "ready").length, total: steps.length }
}
