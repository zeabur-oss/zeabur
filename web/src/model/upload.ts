// Uploading a folder to a Build that builds one: a plan creates a BuildRun, which waits for the
// folder; once Zeabur Builder has made a place for it, the packed folder goes to Zeabur, which
// pushes it to the registry, and the run builds it. The folder stays in memory until the upload is
// done, so a page that was left open can try again; nothing is kept once it is closed.
import { toast } from "sonner"

import { applyPlan } from "@/model/apply"
import { ApiError, localProblem, toProblem, type Problem, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { buildsQuery } from "@/api/queries/deployments"
import { refresh } from "@/api/query-client"
import { projectChanged } from "@/api/queries/projects"
import { sendSource } from "@/api/source"
import type { Translate } from "@/i18n"
import { listItems } from "@/lib/status"
import { store } from "@/lib/stores"
import { turns } from "@/lib/turns"
import { createdRun, runFinished, type BuildRun } from "@/model/builds"
import type { Unfinished } from "@/model/effects"

export type UploadStage = "starting" | "sending"

export type UploadState =
  | { phase: "running"; stage: UploadStage; sent: number; total: number }
  | { phase: "failed"; stage: UploadStage; problem: Problem; unknown?: boolean }
  | { phase: "done" }

interface Entry {
  state: UploadState
  /** Kept while the upload can still be tried again. */
  blob?: Blob
}

const uploads = store<Record<string, Entry>>({})

/** The uploads started for each Build, by [`keyOf`]. */
const started = new Map<string, ReturnType<typeof turns>>()

const keyOf = (project: string, build: string) => `${project}/${build}`

const change = (key: string, state: UploadState, blob?: Blob) =>
  uploads.set({ ...uploads.get(), [key]: { state, blob } })

/** The upload under way or last tried for the Build. */
export const useUpload = (project: string, build: string): UploadState | undefined =>
  uploads.useValue()[keyOf(project, build)]?.state

const PLACE_WAIT_MS = 90_000
const POLL_MS = 1_000

/**
 * Waits until the run takes its folder, has ended, or `timeout` ms pass, and gives it as it is
 * then. `read` gives the run as it is now.
 */
export async function waitForPlace(
  read: () => Promise<BuildRun | undefined>,
  {
    timeout = PLACE_WAIT_MS,
    interval = POLL_MS,
    sleep = (ms: number) => new Promise((r) => setTimeout(r, ms)),
  } = {},
): Promise<BuildRun | undefined> {
  for (let waited = 0; waited <= timeout; waited += interval) {
    const run = await read()
    if (run && (run.takesUpload || runFinished(run))) return run
    await sleep(interval)
  }
  return undefined
}

export interface UploadStart {
  project: string
  build: string
  blob: Blob
  /** The run that waits for the folder; left out: create one first. */
  run?: string
  t: Translate
}

/** Uploads `blob` to `build`; the state is in [`uploads`]. A later upload to the same Build stops
 * this one, which then shows nothing more. */
export async function startUpload({ project, build, blob, run: made, t }: UploadStart) {
  const key = keyOf(project, build)
  const total = blob.size
  let stage: UploadStage = "starting"
  const start = started.get(key) ?? turns()
  started.set(key, start)
  const current = start()
  const show = (state: UploadState, kept?: Blob) => {
    if (current()) change(key, state, kept)
  }
  const running = (sent = 0) => show({ phase: "running", stage, sent, total }, blob)
  const readAgain = () => {
    void refresh(buildsQuery(project))
    void projectChanged(project)
  }
  const failed = ({ end, problem }: Unfinished) => {
    const unknown = end === "unknown" || !!problem.unknown
    show({ phase: "failed", stage, problem, unknown }, blob)
    if (unknown) readAgain()
  }
  try {
    running()
    let name = made
    if (!name) {
      const changes: Schemas.Change[] = [{ op: "upload", build }]
      const plan = await zeabur.planProject(project, { changes })
      if (!current()) return
      const ending = await applyPlan(project, changes, plan)
      if (ending.end !== "done") return failed(ending)
      name = createdRun(plan)
    }
    if (!name) throw notReady()
    const run = await waitForPlace(async () => {
      const { runs } = await zeabur.getProjectBuilds(project)
      return listItems(runs)?.find((r) => r.name === name)
    })
    if (!current()) return
    if (!run?.takesUpload) throw notReady(run?.message)
    stage = "sending"
    running()
    await sendSource(project, name, blob, running, current)
    readAgain()
    if (!current()) return
    show({ phase: "done" })
    toast.success(t("upload.sent", build))
  } catch (error) {
    show({ phase: "failed", stage, problem: toProblem(error) }, blob)
  }
}

const notReady = (why?: string | null) =>
  new ApiError(503, localProblem(503, why ?? "Zeabur Builder did not get ready for the folder."))

/** Tries a failed upload again with the folder still in memory. */
export function retryUpload(project: string, build: string, t: Translate) {
  const blob = uploads.get()[keyOf(project, build)]?.blob
  if (blob) void startUpload({ project, build, blob, t })
}
