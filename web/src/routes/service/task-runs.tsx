import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import { taskRunsQuery } from "@/api/queries"
import { reading, type Reading, isUnread, type Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import type { Act } from "@/components/act"
import { EmptyLine } from "@/components/empty-page"
import { Ago, DayTime, More } from "@/components/bits"
import { useGate } from "@/components/gate"
import type { Gate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { FactValue, OverviewFact } from "@/components/overview-card"
import { FoldedRows } from "@/components/section"
import { Schedule } from "@/components/schedule"
import { StatusDot } from "@/components/status"
import { useI18n, useT, type Translate } from "@/i18n"
import { capitalized, formatDay, formatDayTime, formatTime } from "@/lib/format"
import { podLogsLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import type { Service } from "@/model/service"
import { Group } from "@/components/group"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type Run = Schemas.TaskRun

/** The expression as `describeCron` reads a zone: `CRON_TZ=` in front. */
export const zoned = (cron: string, zone?: string | null) =>
  zone ? `CRON_TZ=${zone} ${cron}` : cron

export function TaskWhen({ schedule }: { schedule: Schemas.TaskSchedule }) {
  const t = useT()
  return (
    <span className="flex flex-wrap items-center gap-x-2">
      <Schedule cron={zoned(schedule.cron, schedule.timeZone)} />
      {schedule.suspended ? <Badge variant="secondary">{t("tasks.paused")}</Badge> : null}
    </span>
  )
}

/** The runs drawn side by side. */
const BARS = 14

/** Pausing a CronJob's schedule and running it now; neither for another service. */
export function useTaskActions(project: string, service: Service) {
  const t = useT()
  const gate = useGate(project, "changeServices")
  const planner = usePlanner(project, undefined, true)
  const query = useQuery({
    ...taskRunsQuery(project, service.name),
    enabled: service.schedule != null,
  })
  if (!service.schedule) return { dialog: null }
  const by = { t, service, gate, planner }
  return {
    pause: pauseAct(by),
    runNow: runNowAct({ ...by, runs: reading(query) }),
    nextAt: query.data?.nextAt,
    dialog: planner.dialog,
  }
}

const runHealth = (run: Run) => (run.status === "succeeded" ? "ok" : run.health)

/** When a CronJob ran last and runs next. */
export function TaskFacts({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const { locale } = useI18n()
  const words = useRunWords()
  const runs = useQuery(taskRunsQuery(project, service.name))
  if (!runs.data) return null
  const { nextAt } = runs.data
  const [last] = runs.data.runs
  return (
    <>
      <OverviewFact label={t("tasks.last")}>
        <FactValue>
          {last ? (
            <>
              {last.status === "succeeded" ? null : <StatusDot health={runHealth(last)} />}
              <Tooltip content={last.startedAt ? formatTime(last.startedAt, locale) : last.name}>
                <span>
                  {t("common.clauses", [
                    ...(last.startedAt ? [capitalized(formatDayTime(last.startedAt, locale))] : []),
                    words(last),
                  ])}
                </span>
              </Tooltip>
            </>
          ) : (
            t("tasks.noneYet")
          )}
        </FactValue>
      </OverviewFact>
      <OverviewFact label={t("tasks.next")}>
        <FactValue>
          {nextAt ? (
            <DayTime iso={nextAt} />
          ) : (
            t(service.schedule?.suspended ? "tasks.nextPaused" : "tasks.nextUnknown")
          )}
        </FactValue>
      </OverviewFact>
    </>
  )
}

const secondsOf = (run: Run) =>
  run.startedAt && run.finishedAt
    ? Math.max(0, Math.round((Date.parse(run.finishedAt) - Date.parse(run.startedAt)) / 1000))
    : undefined

/** How a run ended, and how long it took. */
function useRunWords() {
  const t = useT()
  return (run: Run): string => {
    const seconds = secondsOf(run)
    return t("common.clauses", [
      t(`tasks.ended.${run.status}`),
      ...(seconds === undefined ? [] : [t("tasks.took", seconds)]),
    ])
  }
}

/** The last runs side by side, oldest first, each as tall as it took long. The one pointed at, or
 * else the newest, is said above them. */
export function RecentRuns({
  project,
  service,
  onAll,
}: {
  project: string
  service: Service
  onAll: () => void
}) {
  const t = useT()
  const query = useQuery(taskRunsQuery(project, service.name))
  const runs = query.data?.runs.slice(0, BARS).toReversed() ?? []
  return (
    <Group
      id="runs"
      title={runs.length > 1 ? t("tasks.lastRuns", runs.length) : t("tasks.runs")}
      action={<More onClick={onAll}>{t("overview.seeAll")}</More>}
    >
      {query.isPending ? (
        <div className="p-4">
          <LoadingRows label={t("common.loading")} rows={2} />
        </div>
      ) : isUnread(query) ? (
        <div className="p-4">
          <Problem error={query.error} />
        </div>
      ) : runs.length === 0 ? (
        <p className="p-4 text-sm text-secondary">{t("tasks.noRuns")}</p>
      ) : (
        <RunBars project={project} service={service} runs={runs} />
      )}
    </Group>
  )
}

/** The runs, oldest first. */
function RunBars({ project, service, runs }: { project: string; service: Service; runs: Run[] }) {
  const t = useT()
  const { locale } = useI18n()
  const words = useRunWords()
  const logs = useLogsReadable(project)
  const [over, setOver] = useState<string>()
  const shown = runs.find((run) => run.name === over) ?? runs.at(-1)
  const longest = Math.max(...runs.map((run) => secondsOf(run) ?? 0), 1)
  const when = (run: Run) =>
    run.startedAt ? capitalized(formatDayTime(run.startedAt, locale)) : run.name
  const day = (run?: Run) => (run?.startedAt ? formatDay(run.startedAt, locale) : "")
  return (
    <div className="p-4">
      {shown ? (
        <p className="flex flex-wrap items-center gap-x-2 text-sm text-main">
          <StatusDot health={runHealth(shown)} />
          <span className="font-medium">{when(shown)}</span>
          <span className="text-secondary">{words(shown)}</span>
        </p>
      ) : null}
      <ol className="mt-4 flex h-24 items-end gap-1.5" onPointerLeave={() => setOver(undefined)}>
        {runs.map((run) => {
          const pod = run.pods.at(-1)
          const point = {
            onPointerEnter: () => setOver(run.name),
            onFocus: () => setOver(run.name),
          }
          const label = t("common.clauses", [when(run), words(run)])
          const bar = (
            <span
              className={cn(
                "h-(--h) w-full rounded-sm",
                barColour[run.status],
                run === shown ? undefined : "opacity-25",
              )}
              style={{ "--h": `${Math.max(12, ((secondsOf(run) ?? 0) / longest) * 100)}%` }}
            />
          )
          return (
            <li key={run.name} className="flex h-full min-w-0 flex-1">
              {pod && logs ? (
                <Link
                  {...podLogsLink(project, service, pod)}
                  aria-label={label}
                  className="flex size-full items-end rounded-sm"
                  {...point}
                >
                  {bar}
                </Link>
              ) : (
                <span role="img" aria-label={label} className="flex size-full items-end" {...point}>
                  {bar}
                </span>
              )}
            </li>
          )
        })}
      </ol>
      <p className="mt-2 flex justify-between text-xs text-tertiary tabular-nums">
        <span>{day(runs[0])}</span>
        {runs.length > 1 ? <span>{day(runs.at(-1))}</span> : null}
      </p>
    </div>
  )
}

const barColour = {
  succeeded: "bg-usage-normal",
  failed: "bg-fail",
  running: "bg-progress",
} as const

/** Every run the cluster keeps, with its logs. */
export function TaskRuns({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const runs = useQuery(taskRunsQuery(project, service.name))
  return (
    <Group id="runs" title={t("tasks.runs")}>
      {runs.isPending ? (
        <div className="px-4 py-3">
          <LoadingRows label={t("common.loading")} rows={2} />
        </div>
      ) : isUnread(runs) ? (
        <div className="px-4 py-3">
          <Problem error={runs.error} />
        </div>
      ) : (
        <>
          <RunList project={project} service={service} runs={runs.data.runs} />
          <KeptRuns service={service} runs={runs.data.runs} />
        </>
      )}
    </Group>
  )
}

/** Why the list is shorter than the runs there were: Kubernetes removes the rest. */
function KeptRuns({ service, runs }: { service: Service; runs: Run[] }) {
  const t = useT()
  const { schedule } = service
  if (!schedule || runs.length === 0 || runs.length >= BARS) return null
  return (
    <p className="px-4 py-3 type-meta text-secondary">
      {t("tasks.kept", schedule.keepSucceeded, schedule.keepFailed)}
    </p>
  )
}

interface Acting {
  t: Translate
  service: Service
  gate: Gate
  planner: ReturnType<typeof usePlanner>
}

/** Stops or starts runs on schedule. */
function pauseAct({ t, service, gate, planner }: Acting): Act | undefined {
  if (service.provenance.tool) return undefined
  const suspended = service.schedule?.suspended === true
  return {
    label: t(suspended ? "tasks.resume" : "tasks.pause"),
    gate,
    run: () =>
      void planner.plan({
        title: t(suspended ? "tasks.resumeTitle" : "tasks.pauseTitle", service.name),
        changes: [{ op: "editTask", cronJob: service.name, paused: !suspended }],
        service: { kind: service.kind, name: service.name },
      }),
  }
}

/** What the task's overlap rule does with the runs that are going. */
function overlapOf(service: Service, runs: Reading<Schemas.TaskRuns>) {
  const rule = service.schedule?.concurrency
  const going = runs.state === "known" ? runs.data.runs.filter((r) => r.status === "running") : []
  return {
    going,
    skipped: rule === "forbid" && going.length > 0,
    stops: rule === "replace" && going.length > 0,
    waits: rule !== "allow" && runs.state === "loading",
    unread: rule !== "allow" && runs.state === "failed",
  }
}

/** Run now, as the task's overlap rule lets it: not while a run is going when it skips, and
 * saying which runs stop when it replaces. */
function runNowAct({
  t,
  service,
  gate,
  planner,
  runs,
}: Acting & { runs: Reading<Schemas.TaskRuns> }): Act {
  const { going, skipped, stops, waits, unread } = overlapOf(service, runs)
  const names = () =>
    t(
      "common.list",
      going.map((run) => run.name),
    )
  const notes = stops
    ? [t("tasks.replaceStops", names())]
    : unread
      ? [t("tasks.runsUnread")]
      : undefined
  return {
    label: t("tasks.runNow"),
    gate,
    blocked: skipped ? t("tasks.overlapSkips") : undefined,
    waits,
    run: () =>
      void planner.plan({
        title: t("tasks.runTitle", service.name),
        changes: [{ op: "runTask", cronJob: service.name }],
        service: { kind: service.kind, name: service.name },
        notes,
      }),
  }
}

function RunList({ project, service, runs }: { project: string; service: Service; runs: Run[] }) {
  const t = useT()
  const logs = useLogsReadable(project)
  if (runs.length === 0) return <EmptyLine>{t("tasks.noRuns")}</EmptyLine>
  return (
    <FoldedRows items={runs} limit={BARS} keyOf={(run) => run.name}>
      {(run) => <RunRow project={project} service={service} run={run} logs={logs} />}
    </FoldedRows>
  )
}

function RunRow({
  project,
  service,
  run,
  logs,
}: {
  project: string
  service: Service
  run: Run
  logs: boolean
}) {
  const t = useT()
  const pod = run.pods.at(-1)
  return (
    <div className="flex min-w-0 items-center gap-2.5 px-4 py-2.5">
      <StatusDot health={runHealth(run)} />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex min-w-0 items-center gap-2 type-body">
          <span className="font-medium">{t(`tasks.run.${run.status}`)}</span>
          {run.manual ? <Badge variant="secondary">{t("tasks.manual")}</Badge> : null}
        </span>
        <span className="truncate type-meta text-muted-foreground" translate="no">
          {run.name}
        </span>
      </span>
      <Ago iso={run.startedAt} className="shrink-0 type-meta text-muted-foreground" />
      {pod && logs ? (
        <Link
          {...podLogsLink(project, service, pod)}
          className="shrink-0 type-meta text-secondary outline-none hover:text-main focus-visible:underline"
          aria-label={t("pod.logsOf", pod)}
        >
          {t("tab.logs")}
        </Link>
      ) : null}
    </div>
  )
}
