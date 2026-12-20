// How far a component Job has come, from the steps the server read from its log.
import type { Schemas } from "@/api/client"

type Job = Schemas.ComponentJob

const steps = (job: Job) => job.releases.flatMap((r) => r.steps)

/** The part done, from 0 to 1: a step that runs counts as half. */
export function jobShare(job: Job) {
  if (job.state === "succeeded") return 1
  const all = steps(job)
  if (all.length === 0) return 0
  const done = all.filter((s) => s.state === "done").length
  const running = all.some((s) => s.state === "running") ? 0.5 : 0
  return (done + running) / all.length
}

/** Steps done, and in all. */
export function jobSteps(job: Job) {
  const all = steps(job)
  return { done: all.filter((s) => s.state === "done").length, total: all.length }
}

/** A Job the page shows until the person closes it: one that runs, one that failed, and one that
 * succeeded since `since` (ms). A failed one stays, since it waits for the person. */
export function shownJobs(jobs: Job[], since: number, dismissed: ReadonlySet<string>) {
  return jobs.filter(
    (job) =>
      !dismissed.has(jobKey(job)) &&
      (job.state !== "succeeded" ||
        (job.finishedAt != null && Date.parse(job.finishedAt) >= since)),
  )
}

/** One run of a component's Job: its name is the same for every run. */
export const jobKey = (job: Job) => `${job.name}@${job.createdAt ?? ""}`

/** Whether `after` has a run that ended and had not ended in `before`, including one that ended
 * before it was first seen. */
export const anyEnded = (before: Job[], after: Job[]) =>
  after.some(
    (a) =>
      a.state !== "running" &&
      !before.some((b) => jobKey(b) === jobKey(a) && b.state !== "running"),
  )
