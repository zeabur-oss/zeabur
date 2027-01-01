// One build run on the Deployments tab: how it went, why it failed, its steps, its raw log and what
// the agent planned.
import { useQuery } from "@tanstack/react-query"
import { Link, useParams } from "@tanstack/react-router"
import { useState } from "react"

import { toProblem, isUnread } from "@/api/client"
import { logsQuery } from "@/api/queries/logs"
import { Segmented } from "@/components/bits"
import { RunPhases } from "@/components/build-phases"
import { BuildsNotAllowed } from "@/components/builds-not-allowed"
import { Problem } from "@/components/problem"
import { useNow } from "@/lib/page-visible"
import { useI18n, useT, type Translate } from "@/i18n"
import {
  durationOf,
  planStop,
  reasonKey,
  refusedBy,
  runFinished,
  shortSha,
  type Build,
  type BuildRun,
} from "@/model/builds"
import { LetAiWrite, RefusedByProvider } from "@/routes/service/build-ai"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

const words = {
  Pending: "builds.word.pending",
  Planning: "builds.word.planning",
  Building: "builds.word.building",
  Succeeded: "builds.word.succeeded",
  Failed: "builds.word.failed",
  Cancelled: "builds.word.cancelled",
} as const

export function phaseWord(t: Translate, run?: BuildRun) {
  const key = run?.phase ? words[run.phase as keyof typeof words] : undefined
  return key ? t(key) : t("builds.word.none")
}

const triggers = {
  webhook: "builds.trigger.webhook",
  poll: "builds.trigger.poll",
  manual: "builds.trigger.manual",
} as const

/** What started a run, how long it took and its server. */
export function useRunFacts(run: BuildRun): string[] {
  const t = useT()
  const now = useNow(1000, !!run.startedAt && !runFinished(run))
  const ms = durationOf(run, now)
  const trigger = run.trigger ? triggers[run.trigger as keyof typeof triggers] : undefined
  return [
    trigger ? t(trigger) : undefined,
    ms === undefined ? undefined : t("builds.took", Math.round(ms / 1000)),
    run.node ? t("builds.server", run.node) : undefined,
  ].filter((fact) => fact !== undefined)
}

/** A run's commit, or the uploaded folder's digest. */
export function RunRevision({ run }: { run: BuildRun }) {
  return run.revision ? (
    <span className="font-mono text-xs font-normal text-secondary" translate="no">
      {shortSha(run.revision)}
    </span>
  ) : null
}

/** Why a run failed, then its steps, what the agent planned and its raw log. */
export function RunRecord({
  project,
  run,
  build,
  newest,
}: {
  project: string
  run: BuildRun
  build: Build
  newest: boolean
}) {
  const t = useT()
  return (
    <>
      {run.phase === "Failed" || run.reason === "ModelKeyMissing" ? (
        <FailedRun project={project} run={run} build={build} newest={newest} />
      ) : null}
      <RunPhases project={project} run={run} build={build} newest={newest}>
        <Said run={run} />
        {run.plan ? <AgentPlan report={run.plan} /> : null}
        {run.pod ? (
          <RawLog project={project} pod={run.pod} containers={run.containers} />
        ) : runFinished(run) ? (
          <p className="text-sm text-secondary">{t("builds.logsGone")}</p>
        ) : null}
      </RunPhases>
    </>
  )
}

/** The build ran out of memory: raise the project's build memory, in its settings. */
function OutOfMemory() {
  const t = useT()
  const { project } = useParams({ strict: false }) as { project: string }
  return (
    <p className="text-sm text-fail-strong">
      {t("builds.reason.OutOfMemory")}{" "}
      <Link
        to="/projects/$project/settings"
        params={{ project }}
        hash="builds"
        className="font-medium underline underline-offset-2"
      >
        {t("builds.oom.open")}
      </Link>
    </p>
  )
}

/** Why a run failed, in a sentence. */
function FailedRun({
  project,
  run,
  build,
  newest,
}: {
  project: string
  run: BuildRun
  build: Build
  newest: boolean
}) {
  const t = useT()
  const latest = newest ? build : undefined
  const refused = refusedBy(run.plan)
  if (latest && refused) return <RefusedByProvider project={project} what={refused} />
  if (latest?.builder === "railpack" && run.reason === "PlanFailed")
    return <LetAiWrite project={project} build={latest.name} />
  if (run.reason === "NamespaceNotAllowed")
    return (
      <div className="text-sm text-fail-strong">
        <BuildsNotAllowed />
      </div>
    )
  if (run.reason === "OutOfMemory") return <OutOfMemory />
  return <p className="text-sm text-fail-strong">{t(failureKey(run, build))}</p>
}

/** The sentence for a failure that has no way out of its own. */
function failureKey(run: BuildRun, build: Build) {
  if (build.archive && run.reason === "SourceFailed" && !run.revision)
    return "builds.reason.noFolder"
  const stop = planStop(run.plan)
  return stop ? (`builds.reason.stopped.${stop}` as const) : reasonKey(run.reason)
}

/** The builder's own words, when no step below shows them. */
function Said({ run }: { run: BuildRun }) {
  if (!run.message || run.phases.some((p) => p.state === "failed")) return null
  return (
    <pre
      className="max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 wrap-anywhere whitespace-pre-wrap text-main"
      lang="en"
      translate="no"
    >
      {run.message}
    </pre>
  )
}

const dockerfileFrom = {
  agent: "builds.agent.from.agent",
  previous: "builds.agent.from.previous",
  repository: "builds.agent.from.repository",
} as const

type PlanReport = NonNullable<BuildRun["plan"]>

/** The facts of a plan that has them, as label and value. */
function planFacts(t: Translate, locale: string, report: PlanReport) {
  const count = (n?: number) => (n ?? 0).toLocaleString(locale)
  const tokens = t("builds.agent.tokenCount", count(report.inputTokens), count(report.outputTokens))
  const facts: [string, string][] = [
    [t("builds.agent.language"), [report.language, report.version].filter(Boolean).join(" ")],
    [t("builds.agent.port"), report.port ? String(report.port) : ""],
    [t("builds.agent.buildVariables"), (report.buildVariables ?? []).join(", ")],
    [t("builds.agent.runtimeVariables"), (report.runtimeVariables ?? []).join(", ")],
    [t("builds.agent.tokens"), report.inputTokens || report.outputTokens ? tokens : ""],
  ]
  return facts.filter(([, value]) => value)
}

/** What the agent planned in this run: where the Dockerfile came from, what the model found and
 * the tokens it used. */
function AgentPlan({ report }: { report: PlanReport }) {
  const t = useT()
  const { locale } = useI18n()
  const facts = planFacts(t, locale, report)
  const from = dockerfileFrom[report.dockerfile as keyof typeof dockerfileFrom]
  if (!from && facts.length === 0) return null
  return (
    <section aria-label={t("builds.agent.title")} className="flex flex-col gap-2">
      <h3 className="text-sm font-medium">{t("builds.agent.title")}</h3>
      {from ? <p className="text-sm text-secondary">{t(from)}</p> : null}
      <dl className="flex flex-wrap gap-x-6 gap-y-1 text-sm empty:hidden">
        {facts.map(([label, value]) => (
          <div key={label} className="flex min-w-0 items-baseline gap-2">
            <dt className="shrink-0 text-secondary">{label}</dt>
            <dd className="min-w-0 font-mono text-xs wrap-anywhere" translate="no">
              {value}
            </dd>
          </div>
        ))}
      </dl>
    </section>
  )
}

function RawLog({
  project,
  pod,
  containers,
}: {
  project: string
  pod: string
  containers: string[]
}) {
  const t = useT()
  const [raw, setRaw] = useState(false)
  return (
    <>
      <Button variant="ghost" size="xs" className="-ml-2 self-start" onClick={() => setRaw(!raw)}>
        {t(raw ? "builds.hideRawLog" : "builds.rawLog")}
      </Button>
      {raw ? <PodLogs project={project} pod={pod} containers={containers} /> : null}
    </>
  )
}

function PodLogs({
  project,
  pod,
  containers,
}: {
  project: string
  pod: string
  containers: string[]
}) {
  const t = useT()
  const [container, setContainer] = useState(
    containers.includes("build") ? "build" : (containers.at(-1) ?? ""),
  )
  const logs = useQuery(
    logsQuery(project, pod, { container, tailLines: 2000, previous: false, timestamps: false }),
  )
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-2">
      {containers.length > 1 ? (
        <Segmented
          label={t("builds.step")}
          value={container}
          options={containers.map((c) => ({ value: c, label: c }))}
          onChange={setContainer}
        />
      ) : null}
      {logs.isPending ? (
        <Skeleton variant="card" className="h-40 w-full" />
      ) : isUnread(logs) ? (
        toProblem(logs.error).unavailableLog ? (
          <p className="text-sm text-secondary">{t("builds.noLogsYet")}</p>
        ) : (
          <Problem error={logs.error} />
        )
      ) : (
        <pre
          className="max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 text-main"
          translate="no"
        >
          {logs.data.lines.join("\n") || t("builds.emptyLog")}
        </pre>
      )}
    </div>
  )
}
