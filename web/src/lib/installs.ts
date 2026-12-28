// The component installs and removals this tab drives. Kept here, outside the dialog, so an
// install goes on while the person moves between pages; the server runs nothing in the background.
import type { Schemas } from "@/api/client"
import { queryClient } from "@/api/queries"
import { applyComponent, planComponent } from "@/api/zeabur"
import { store } from "@/lib/stores"

/** How long the tab waits before it reads how far the cluster has come. */
const POLL_MS = 3_000

export interface Install {
  id: string
  name: string
  action: Schemas.ComponentAction
  values: Schemas.ComponentRequestValues
  /** The fields Zeabur takes over from other tools, as the person reviewed them. */
  takeOver: Schemas.TakeOver[]
  /** The settings the person started editing. */
  base?: Schemas.ComponentPlan
  /** The plan as last read. */
  plan?: Schemas.ComponentPlan
  running: boolean
  /** A step of this run was written. */
  wrote?: boolean
  error?: Error
}

export const installs = store<Install[]>([])

export const installOf = (list: Install[], id: string) => list.find((i) => i.id === id)

const update = (id: string, change: Partial<Install>) => {
  // Only an unfinished install needs the submitted values, including Secret keys, to retry.
  const next = change.plan?.done ? { ...change, values: {} } : change
  installs.set(installs.get().map((i) => (i.id === id ? { ...i, ...next } : i)))
}

/** Whether reading the plan again changes nothing: it is done, or no step is due and nothing is on
 * its way. */
const stopped = (plan: Schemas.ComponentPlan) => {
  const states = [...plan.steps, ...plan.checks].map((s) => s.state)
  return plan.done || states.includes("failed") || (!plan.next && !states.includes("waiting"))
}

type Job = Pick<Install, "id" | "name" | "action" | "values" | "takeOver" | "base">

export const settingsVersions = ({ releases }: Schemas.ComponentPlan) =>
  Object.fromEntries(releases.map((r) => [`${r.component}/${r.release}`, r.settingsVersion]))

/** Carries out the plan the person `reviewed`: writes each step when it is due, and reads the plan
 * until the plan is done or stops. One run per component; starting it again replaces the last. */
export function startInstall(job: Job, reviewed: Schemas.ComponentPlan) {
  const current = installOf(installs.get(), job.id)
  if (current?.running) return
  installs.set([
    ...installs.get().filter((i) => i.id !== job.id),
    { ...job, plan: reviewed, running: true },
  ])
  void run(job, reviewed)
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

async function run({ id, action, values, takeOver }: Job, reviewed: Schemas.ComponentPlan) {
  const request = { action, values, takeOver, settingsVersions: settingsVersions(reviewed) }
  const read = () => planComponent(id, request)
  try {
    let plan = reviewed
    // Stops early when the install was forgotten.
    while (installOf(installs.get(), id)) {
      const due = plan.next
      plan = due
        ? (await applyComponent(id, { ...request, ...reviewedStep(reviewed, due) })).plan
        : await read()
      request.settingsVersions = settingsVersions(plan)
      update(id, { plan, error: undefined, ...(due && { wrote: true }) })
      if (stopped(plan)) break
      await sleep(POLL_MS)
    }
  } catch (error) {
    // The plan shows what the cluster has now, for the person to review before they go on.
    const plan = await read().catch(() => undefined)
    update(id, {
      error: error instanceof Error ? error : new Error(String(error)),
      ...(plan && { plan }),
    })
  }
  update(id, { running: false })
  // A new component can change any page: build requirements, metrics history, templates.
  void queryClient.invalidateQueries()
}

/** The step `id` with the writes the person reviewed for it. */
const reviewedStep = ({ catalogVersion, steps }: Schemas.ComponentPlan, id: string) => ({
  catalogVersion,
  step: {
    id,
    writes: (steps.find((step) => step.id === id)?.writes ?? []).map(
      ({ op, kind, name, namespace, uid }) => ({ op, kind, name, namespace, uid }),
    ),
  },
})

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
