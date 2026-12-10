// PROTOTYPE (proto/build-log): one build as fetch → plan → build → push. Throwaway.
//
// The build steps come from the real `getBuildRunSteps` answer. Fetch and plan are stubbed here:
// the API reads only the `build` container's log and `status.steps`, and drops the `fetch` and
// `plan` containers' logs and `status.phaseDurations`.
import type { Build, BuildRun, BuildStep, BuildSteps } from "@/model/builds"
import { runFinished } from "@/model/builds"

export type PhaseKey = "fetch" | "plan" | "build" | "push"
export type PhaseState = "waiting" | "running" | "done" | "failed" | "skipped"

export interface Phase {
  key: PhaseKey
  title: string
  state: PhaseState
  seconds?: number
  summary: string
  /** Output of a phase that has no steps (fetch, plan). */
  lines: string[]
  error?: string
  steps: BuildStep[]
}

const phaseTitles: Record<PhaseKey, string> = {
  fetch: "取得程式碼",
  plan: "分析專案",
  build: "建置映像檔",
  push: "推送映像檔",
}

const isPush = (s: BuildStep) => /^exporting to image|^pushing|^exporting cache/i.test(s.name)

/** A step's name in plain words, and BuildKit's own name for it. */
export function stepLabel(name: string): { title: string; detail?: string; count?: string } {
  const numbered = name.match(/^\[(\d+\/\d+)\]\s+(\S+)\s*(.*)$/)
  if (numbered) {
    const [, count, verb, rest] = numbered as unknown as [string, string, string, string]
    if (verb === "FROM")
      return { title: "基礎映像檔", detail: rest.replace(/^docker\.io\/library\//, ""), count }
    if (verb === "RUN") return { title: rest, count }
    if (verb === "COPY") return { title: "複製檔案", detail: `COPY ${rest}`, count }
    if (verb === "WORKDIR") return { title: "切換工作目錄", detail: `WORKDIR ${rest}`, count }
    return { title: `${verb} ${rest}`, count }
  }
  if (/^\[internal\] load build definition/.test(name)) return { title: "讀取 Dockerfile" }
  const meta = name.match(/^\[internal\] load metadata for (.*)$/)
  if (meta)
    return { title: "查詢基礎映像檔", detail: meta[1]?.replace(/^docker\.io\/library\//, "") }
  if (/^\[internal\] load build context/.test(name)) return { title: "傳送程式碼給建置器" }
  if (/^exporting to image/.test(name)) return { title: "打包並推送映像檔" }
  return { title: name }
}

export function seconds(s: number | undefined | null): string {
  if (s === undefined || s === null) return ""
  if (s < 60) return `${s < 10 ? s.toFixed(1) : Math.round(s)} 秒`
  const m = Math.floor(s / 60)
  const r = Math.round(s % 60)
  return r ? `${m} 分 ${r} 秒` : `${m} 分`
}

const sum = (steps: BuildStep[]) => steps.reduce((total, s) => total + (s.seconds ?? 0), 0)

function stateOf(steps: BuildStep[], finished: boolean): PhaseState {
  if (steps.some((s) => s.state === "failed")) return "failed"
  if (steps.some((s) => s.state === "running") && !finished) return "running"
  if (steps.length > 0 && steps.every((s) => s.state === "succeeded")) return "done"
  return "waiting"
}

/** The four phases of `run`, from its steps and (stubbed) fetch and plan. */
export function phasesOf(run: BuildRun, build: Build, steps: BuildSteps | undefined): Phase[] {
  const finished = runFinished(run)
  const all = steps?.steps ?? []
  const buildSteps = all.filter((s) => !isPush(s))
  const pushSteps = all.filter(isPush)
  const failedAt =
    run.phase === "Failed"
      ? run.reason === "SourceFailed"
        ? "fetch"
        : run.reason === "PlanFailed"
          ? "plan"
          : pushSteps.some((s) => s.state === "failed")
            ? "push"
            : "build"
      : undefined
  const started = run.phase !== "Pending" && run.phase !== undefined && run.phase !== null
  const past = (key: PhaseKey): boolean => {
    const order: PhaseKey[] = ["fetch", "plan", "build", "push"]
    if (run.phase === "Succeeded") return true
    if (failedAt) return order.indexOf(key) < order.indexOf(failedAt as PhaseKey)
    if (run.phase === "Planning") return key === "fetch"
    if (run.phase === "Building") return key === "fetch" || key === "plan"
    return false
  }
  const sha = run.revision?.slice(0, 7) ?? ""
  const branch = run.gitRef?.replace(/^refs\/heads\//, "")

  const fetch: Phase = {
    key: "fetch",
    title: phaseTitles.fetch,
    state:
      failedAt === "fetch" ? "failed" : past("fetch") ? "done" : started ? "running" : "waiting",
    seconds: past("fetch") ? 2.1 : undefined,
    summary: build.archive
      ? "讀取上傳的資料夾"
      : branch
        ? `從 ${branch} 取得 ${sha}`
        : `取得 ${sha}`,
    lines: [],
    error: failedAt === "fetch" ? (run.message ?? undefined) : undefined,
    steps: [],
  }

  const report = run.plan
  const noPlanner = build.builder === "dockerfile"
  const plan: Phase = {
    key: "plan",
    title: phaseTitles.plan,
    state: noPlanner
      ? "skipped"
      : failedAt === "plan"
        ? "failed"
        : past("plan")
          ? "done"
          : run.phase === "Planning"
            ? "running"
            : "waiting",
    seconds: past("plan") ? (report ? 38.4 : 1.4) : undefined,
    summary: noPlanner
      ? "使用專案裡的 Dockerfile，不用分析"
      : report?.stopped
        ? "找不到可以建置的應用程式"
        : report?.language
          ? `${report.language} ${report.version ?? ""}，由 AI 寫出 Dockerfile`
          : "Node.js 專案，用 npm 安裝套件，再執行 npm run build",
    lines: noPlanner
      ? []
      : report
        ? report.stopped
          ? []
          : [
              `語言：${report.language ?? ""} ${report.version ?? ""}`,
              `連接埠：${report.port ?? ""}`,
            ]
        : [
            "↳ Detected Node",
            "↳ Using npm package manager",
            "↳ Found build command npm run build",
            "↳ Found start command npm run start",
            "Wrote plan to /workspace/plan/railpack-plan.json",
          ],
    error: failedAt === "plan" ? (report?.detail ?? run.message ?? undefined) : undefined,
    steps: [],
  }

  const cached = buildSteps.filter((s) => s.cached).length
  const failedStep = buildSteps.find((s) => s.state === "failed")
  const runningStep = [...buildSteps].reverse().find((s) => s.state === "running")
  const buildState: PhaseState =
    failedAt === "build"
      ? "failed"
      : past("build")
        ? "done"
        : run.phase === "Building"
          ? stateOf(buildSteps, finished) === "waiting"
            ? "running"
            : stateOf(buildSteps, finished)
          : "waiting"
  const buildPhase: Phase = {
    key: "build",
    title: phaseTitles.build,
    state: buildState,
    seconds: buildState === "done" || buildState === "failed" ? sum(buildSteps) : undefined,
    summary:
      buildState === "failed" && failedStep
        ? `「${stepLabel(failedStep.name).title}」失敗`
        : buildState === "running" && runningStep
          ? `正在執行「${stepLabel(runningStep.name).title}」`
          : buildState === "waiting"
            ? "分析完成後開始"
            : `${buildSteps.length} 個步驟，${cached} 個沿用上次的結果`,
    lines: [],
    error: failedAt === "build" && !failedStep ? (run.message ?? undefined) : undefined,
    steps: buildSteps,
  }

  const pushState: PhaseState =
    failedAt === "push"
      ? "failed"
      : run.phase === "Succeeded"
        ? "done"
        : stateOf(pushSteps, finished)
  const push: Phase = {
    key: "push",
    title: phaseTitles.push,
    state: pushState === "waiting" && failedAt ? "waiting" : pushState,
    seconds: pushState === "done" ? sum(pushSteps) || 6.2 : undefined,
    summary:
      pushState === "done"
        ? `推送 ${run.tags?.[0] ?? sha} 到映像檔倉庫`
        : failedAt
          ? "沒有推送"
          : "建置完成後推送到映像檔倉庫",
    lines: [],
    steps: pushSteps,
  }
  return [fetch, plan, buildPhase, push]
}

/** The phase to show first: the failed one, else the running one, else none. */
export const focusOf = (phases: Phase[]) =>
  phases.find((p) => p.state === "failed") ?? phases.find((p) => p.state === "running")

/** Runs of cached steps folded into one entry, so a long cached prefix takes one line. */
export function foldCached(steps: BuildStep[]): (BuildStep | { cached: BuildStep[] })[] {
  const out: (BuildStep | { cached: BuildStep[] })[] = []
  for (const step of steps) {
    const last = out.at(-1)
    if (step.cached && last && "cached" in last && Array.isArray(last.cached))
      last.cached.push(step)
    else if (step.cached) out.push({ cached: [step] })
    else out.push(step)
  }
  return out.map((e) =>
    "cached" in e && Array.isArray(e.cached) && e.cached.length === 1 ? e.cached[0]! : e,
  )
}
