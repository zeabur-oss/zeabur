// The component installs and removals this tab drives. Kept here, outside the dialog, so an
// install goes on while the person moves between pages; the server runs nothing in the background.
import type { Schemas } from "@/api/client"
import { queryClient } from "@/api/query-client"
import { applyComponent, planComponent } from "@/api/zeabur"
import { store } from "@/lib/stores"
import { keepAnswers } from "@/model/install-answers"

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
  plan: Schemas.ComponentPlan
  /** A cached answer from before this time cannot replace the last plan. */
  finishedAt?: number
  /** Writes confirmed during this run, in order. */
  written?: Schemas.AppliedObject[]
  /** The displayed plan predates the last failed read. */
  unread?: boolean
  error?: Error
}

export const installs = store<Install[]>([])

export const installOf = (list: Install[], id: string) => list.find((i) => i.id === id)

export const isRunning = (job: Install | undefined) =>
  job !== undefined && job.finishedAt === undefined

/** A read after the run ended replaces its last plan, also when an answer to a write was lost. */
export function localPlan(job: Install | undefined, updatedAt: number) {
  if (!updatedAt || job?.finishedAt === undefined || job.finishedAt > updatedAt) return job?.plan
  return undefined
}

export const settingsLocked = (job: Install | undefined) =>
  isRunning(job) && job?.plan.progress.next !== "changeSettings"

type Job = Pick<Install, "id" | "name" | "action" | "change" | "values" | "takeOver" | "base">

export const settingsVersions = ({ releases }: Schemas.ComponentPlan) =>
  Object.fromEntries(releases.map((r) => [`${r.component}/${r.release}`, r.settingsVersion]))

/** Carries out the plan the person `reviewed`: writes each step when it is due, and reads the plan
 * until the plan is done or stops. One run per component; starting it again replaces the last. */
export function startInstall(job: Job, reviewed: Schemas.ComponentPlan) {
  if (settingsLocked(installOf(installs.get(), job.id))) return
  keepAnswers(job.id, job.action === "install" ? job.base : undefined, job.values)
  const install = { ...job, plan: reviewed }
  installs.set([...installs.get().filter((i) => i.id !== job.id), install])
  void run(install, reviewed)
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

async function run(install: Install, reviewed: Schemas.ComponentPlan) {
  const { id, action, values, takeOver } = install
  const request = { action, values, takeOver, settingsVersions: settingsVersions(reviewed) }
  const read = () => planComponent(id, request)
  const current = () => installs.get().includes(install)
  const update = (change: Partial<Install>) => {
    const next = { ...install, ...change }
    if (next.plan.done) {
      next.values = {}
      keepAnswers(id)
    }
    installs.set(installs.get().map((i) => (i === install ? next : i)))
    install = next
  }

  const remaining = new Map(reviewed.steps.map((step) => [step.id, step]))
  function nextStep(plan: Schemas.ComponentPlan) {
    if (plan.next) return remaining.get(plan.next)
    if (plan.progress.continues) return "wait" as const
  }

  const written: Schemas.AppliedObject[] = []
  async function advance(due: Schemas.ComponentStep | "wait") {
    try {
      if (due === "wait") return await read()
      remaining.delete(due.id)
      const result = await applyComponent(id, {
        ...request,
        catalogVersion: reviewed.catalogVersion,
        step: reviewedStep(due),
      })
      written.push(...(result.written ?? []))
      return result.plan
    } catch (error) {
      if (!current()) return
      // A lost apply answer must never replay the request. Read once for a fresh review.
      const fresh = await read().catch(() => undefined)
      if (due === "wait" && fresh?.progress.continues) return fresh
      if (current()) update(stopped(error, due !== "wait", fresh))
      return undefined
    }
  }

  let due = nextStep(reviewed)
  while (due && current()) {
    const plan = await advance(due)
    if (!current()) return
    if (!plan) break
    request.settingsVersions = settingsVersions(plan)
    update({ plan, written: [...written] })
    due = nextStep(plan)
    if (due) await sleep(POLL_MS)
  }
  if (!current()) return
  update({ finishedAt: Date.now() })
  // A new component can change any page: build requirements, metrics history, templates.
  void queryClient.invalidateQueries()
}

const reviewedStep = ({ id, writes }: Schemas.ComponentStep) => ({
  id,
  writes: writes.map(({ op, kind, name, namespace, uid }) => ({ op, kind, name, namespace, uid })),
})

/** Forgets an install that no longer runs, once the person has seen how it ended. */
export function dismissInstall(id: string) {
  if (isRunning(installOf(installs.get(), id))) return
  installs.set(installs.get().filter((i) => i.id !== id))
}
