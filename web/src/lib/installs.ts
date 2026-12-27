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
  /** The button the person used, before the refreshed catalog loses that distinction. */
  change?: "update" | "applyChanges"
  values: Schemas.ComponentRequestValues
  /** The fields Zeabur takes over from other tools, as the person reviewed them. */
  takeOver: Schemas.TakeOver[]
  /** The settings the person started editing. */
  base?: Schemas.ComponentPlan
  /** The plan as last read. */
  plan?: Schemas.ComponentPlan
  running: boolean
  /** Writes confirmed during this run, in order. */
  written?: Schemas.AppliedObject[]
  /** The displayed plan predates the last failed read. */
  unread?: boolean
  error?: Error
}

export const installs = store<Install[]>([])

export const installOf = (list: Install[], id: string) => list.find((i) => i.id === id)

const update = (id: string, change: Partial<Install>) => {
  // Only an unfinished install needs the submitted values, including Secret keys, to retry.
  const next = change.plan?.done ? { ...change, values: {} } : change
  installs.set(installs.get().map((i) => (i.id === id ? { ...i, ...next } : i)))
}

type Job = Pick<Install, "id" | "name" | "action" | "change" | "values" | "takeOver" | "base">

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

function stopped(
  error: unknown,
  applying: boolean,
  fresh?: Schemas.ComponentPlan,
): Partial<Install> {
  const failure = error instanceof Error ? error : new Error(String(error))
  if (!fresh) return { error: failure, unread: true }
  return { error: applying ? failure : undefined, unread: false, plan: fresh }
}

async function run({ id, action, values, takeOver }: Job, reviewed: Schemas.ComponentPlan) {
  const request = { action, values, takeOver, settingsVersions: settingsVersions(reviewed) }
  const read = () => planComponent(id, request)
  let plan = reviewed
  const written: Schemas.AppliedObject[] = []
  while (installOf(installs.get(), id)) {
    const due = plan.next
    try {
      if (due) {
        const result = await applyComponent(id, { ...request, ...reviewedStep(reviewed, due) })
        written.push(...(result.written ?? []))
        plan = result.plan
      } else {
        plan = await read()
      }
    } catch (error) {
      // A lost apply answer must never replay the request. Read once for a fresh review.
      const fresh = await read().catch(() => undefined)
      if (!due && fresh?.progress.next === "wait") {
        plan = fresh
      } else {
        update(id, stopped(error, Boolean(due), fresh))
        break
      }
    }
    request.settingsVersions = settingsVersions(plan)
    update(id, { plan, written: [...written] })
    if (!plan.next && plan.progress.next !== "wait") break
    await sleep(POLL_MS)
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
