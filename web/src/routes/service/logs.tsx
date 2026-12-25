// A replica's log, or what the log store kept, in one frame with its toolbar.
import { useQuery } from "@tanstack/react-query"
import { useRef, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"

import { toProblem, type Schemas } from "@/api/client"
import { followUrl, logHistoryQuery, logsQuery, type LogOptions } from "@/api/queries"
import { Ago } from "@/components/bits"
import { Problem } from "@/components/problem"
import { Refused } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { isNotInstalled, isRefused, resourceOf } from "@/lib/status"
import { around, type AroundRequest } from "@/model/request-log"
import { failedBefore, logContainers, worstPod, type Pod, type Service } from "@/model/service"
import { AroundNote, AroundPicker } from "@/routes/service/log-around"
import { useLogStream } from "@/routes/service/log-stream"
import {
  ContainerPicker,
  FollowToggle,
  LogOptionsMenu,
  PodPicker,
  isLive,
  RunPicker,
  useRuns,
  type LogSource,
  type Run,
} from "@/routes/service/log-toolbar"
import { LogView, type Level, type LogLook } from "@/routes/service/log-view"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"

/** The run that shows. Until the person chooses one it is the run with the error, so for a replica
 * that keeps crashing the one before its last restart; a restart while they read keeps the run. */
function useRun(
  pod: Pod,
  container: string | undefined,
  asked: boolean | undefined,
  onAsk: (previous?: boolean) => void,
): [Run, (run: Run) => void] {
  const key = `${pod.name} ${container ?? ""}`
  const [opened, setOpened] = useState({ key, previous: failedBefore(pod, container) })
  if (opened.key !== key) setOpened({ key, previous: failedBefore(pod, container) })
  const [range, setRange] = useState<Schemas.PrometheusRange>()
  const [was, setWas] = useState(asked)
  if (asked !== was) {
    setWas(asked)
    if (asked !== undefined) setRange(undefined)
  }
  const choose = (run: Run) => {
    setRange(isLive(run) ? undefined : run)
    onAsk(isLive(run) ? run === "previous" : undefined)
  }
  return [range ?? ((asked ?? opened.previous) ? "previous" : "current"), choose]
}

interface LogsProps {
  project: string
  source: LogSource
  pod?: string
  onPodChange: (pod: string) => void
  /** The container asked for; the pod's first when absent. */
  container?: string
  /** Whether the run before the last restart was asked for; absent when neither run was. */
  previous?: boolean
  onPreviousChange: (previous?: boolean) => void
  /** Chooses between these logs and the requests, where a service has both. */
  picker?: ReactNode
  /** The request to show the logs around, instead of a run's. */
  request?: AroundRequest
}

export function LogsTab(props: LogsProps) {
  const t = useT()
  const pod = props.source.pods.find((p) => p.name === props.pod) ?? worstPod(props.source)
  if (!pod) {
    return (
      <Empty variant="outline">
        {props.picker}
        <EmptyHeader>
          <EmptyTitle>{t("logs.noPods")}</EmptyTitle>
          <EmptyDescription>{t("logs.noPodsBody")}</EmptyDescription>
        </EmptyHeader>
      </Empty>
    )
  }
  return <PodLogs {...props} shown={pod} />
}

function useContainer(source: LogSource, pod: Pod, asked?: string) {
  const containers = logContainers(pod, source.containers)
  const [picked = asked, setContainer] = useState<string>()
  const container = picked && containers.includes(picked) ? picked : containers[0]
  return { containers, container, setContainer }
}

/** The logs of a run, or with `request` those around it, with the look chosen for both. */
function PodLogs({ picker, request, ...props }: LogsProps & { shown: Pod }) {
  const { source, shown: pod } = props
  const { containers, container, setContainer } = useContainer(source, pod, props.container)
  const [run, setRun] = useRun(pod, container, props.previous, props.onPreviousChange)
  const [filter, setFilter] = useState("")
  const [level, setLevel] = useState<Level>("all")
  const [timestamps, setTimestamps] = useState(true)
  const [wrap, setWrap] = useState(true)
  const linesRef = useRef<string[]>(undefined)
  const frame: Frame = {
    project: props.project,
    source,
    pod,
    container: containers.length > 1 ? container : undefined,
    run,
    onRun: setRun,
    look: { filter, level, onLevel: setLevel, wrap, timestamps, linesRef },
    toolbar: ({ whose, time, follow, file }) => (
      <div className="flex flex-wrap items-center gap-2 border-b border-main p-3">
        {picker}
        {whose}
        <ContainerPicker names={containers} chosen={container} onChange={setContainer} />
        {time}
        <LogFilter value={filter} onChange={setFilter} />
        {follow}
        <LogOptionsMenu
          timestamps={timestamps}
          onTimestamps={setTimestamps}
          wrap={wrap}
          onWrap={setWrap}
          hasLines={() => linesRef.current !== undefined}
          onDownload={() => save(fileName(source, pod, container, file), linesRef.current ?? [])}
          onShell={source.shell && (() => source.shell?.(pod.name))}
        />
      </div>
    ),
  }
  return (
    <div className="flex min-h-105 flex-1 flex-col overflow-hidden rounded-xl border border-v2-border bg-card">
      {request && source.history ? (
        <RequestLogs {...frame} request={request} service={source.history} />
      ) : (
        <RunLogs {...frame} asked={props.pod} onPodChange={props.onPodChange} />
      )}
    </div>
  )
}

interface Frame {
  project: string
  source: LogSource
  pod: Pod
  /** The container to read, when the replica has several. */
  container?: string
  run: Run
  onRun: (run: Run) => void
  look: LogLook
  toolbar: (parts: {
    whose: ReactNode
    time: ReactNode
    follow?: ReactNode
    file: Run | "request"
  }) => ReactNode
}

function RunLogs({
  project,
  source,
  pod,
  container,
  run,
  onRun,
  look,
  toolbar,
  asked,
  onPodChange,
}: Frame & { asked?: string; onPodChange: (pod: string) => void }) {
  const runs = useRuns(!!source.history)
  const [follow, setFollow] = useState(false)
  return (
    <>
      {toolbar({
        whose: <Whose source={source} pod={pod} run={run} onPodChange={onPodChange} />,
        time: <RunPicker run={run} runs={runs} onChange={onRun} />,
        follow: run === "current" ? <FollowToggle on={follow} onChange={setFollow} /> : null,
        file: run,
      })}
      <Replaced asked={asked} pod={pod} run={run} />
      <RunLog
        project={project}
        source={source}
        pod={pod.name}
        container={container}
        run={run}
        follow={follow}
        onCurrentRun={() => onRun("current")}
        look={look}
      />
    </>
  )
}

function RequestLogs({
  project,
  container,
  onRun,
  look,
  toolbar,
  request,
  service,
}: Frame & { request: AroundRequest; service: Pick<Service, "kind" | "name"> }) {
  const runs = useRuns(true)
  return (
    <>
      {toolbar({
        whose: <EveryReplica />,
        time: <AroundPicker request={request} runs={runs} onLeave={onRun} />,
        file: "request",
      })}
      <AroundNote request={request} />
      <History
        key={request.startedAt}
        project={project}
        service={service}
        time={around(request)}
        during={[Date.parse(request.startedAt), Date.parse(request.endedAt)]}
        container={container}
        {...look}
      />
    </>
  )
}

function LogFilter({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const t = useT()
  return (
    <Input
      type="search"
      size="sm"
      value={value}
      onChange={(event) => onChange(event.target.value)}
      aria-label={t("logs.filter")}
      placeholder={t("logs.filter")}
      title={t("logs.filterHint")}
      className="min-w-40 flex-1"
    />
  )
}

function Whose({
  source,
  pod,
  run,
  onPodChange,
}: {
  source: LogSource
  pod: Pod
  run: Run
  onPodChange: (pod: string) => void
}) {
  if (isLive(run)) return <PodPicker source={source} pod={pod} onPodChange={onPodChange} />
  return <EveryReplica />
}

function EveryReplica() {
  const t = useT()
  return (
    <span className="px-2 text-sm text-secondary" title={t("logs.historyHint")}>
      {t("logs.everyReplica")}
    </span>
  )
}

/** Says that the replica a link named gave way to another. */
function Replaced({ asked, pod, run }: { asked?: string; pod: Pod; run: Run }) {
  const t = useT()
  if (!isLive(run) || !asked || asked === pod.name) return null
  return (
    <p role="status" className="border-b border-main px-3 py-2 text-sm text-secondary">
      {t("logs.replaced", asked, pod.name)}
    </p>
  )
}

function fileName(
  source: LogSource,
  pod: Pod,
  container: string | undefined,
  run: Run | "request",
) {
  const parts =
    run !== "request" && isLive(run) ? [pod.name, container] : [source.name, container, run]
  return `${parts.filter(Boolean).join("-")}.log`
}

function save(name: string, lines: string[]) {
  const href = URL.createObjectURL(new Blob([lines.join("\n")], { type: "text/plain" }))
  const a = document.createElement("a")
  a.href = href
  a.download = name
  a.click()
  window.setTimeout(() => URL.revokeObjectURL(href), 1000)
}

/** The log of the run: the log store's for a range, else the replica's, once or as it is written. */
function RunLog({
  project,
  source,
  pod,
  container,
  run,
  follow,
  onCurrentRun,
  look,
}: {
  project: string
  source: LogSource
  pod: string
  container?: string
  run: Run
  follow: boolean
  onCurrentRun: () => void
  look: LogLook
}) {
  if (!isLive(run)) {
    return source.history ? (
      <History
        project={project}
        service={source.history}
        time={{ range: run }}
        container={container}
        {...look}
      />
    ) : null
  }
  const options: LogOptions = {
    container,
    tailLines: 1000,
    previous: run === "previous",
    timestamps: true,
  }
  if (follow && run === "current") {
    const url = followUrl(project, pod, options)
    return <Followed key={url} url={url} pod={pod} {...look} />
  }
  return (
    <Snapshot project={project} pod={pod} options={options} onCurrentRun={onCurrentRun} {...look} />
  )
}

function Snapshot({
  project,
  pod,
  options,
  onCurrentRun,
  ...props
}: { project: string; pod: string; options: LogOptions; onCurrentRun: () => void } & LogLook) {
  const t = useT()
  const logs = useQuery(logsQuery(project, pod, options))
  if (logs.isPending) return <Loading />
  if (logs.isError) {
    const problem = toProblem(logs.error)
    // The kubelet had no log: a container state, not an error. Its 404 is not a pod that went away.
    const reason = problem.unavailableLog
    if (!reason) {
      if (problem.status === 404) return <Gone pod={pod} />
      return <Failed problem={problem} />
    }
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center text-sm">
        <p className="font-medium">{t(`logs.unavailable.${reason}`)}</p>
        <p className="text-muted-foreground">{t(`logs.unavailableFix.${reason}`)}</p>
        <div className="flex gap-2">
          {options.previous ? (
            <Button variant="outline" size="sm" onClick={onCurrentRun}>
              {t("logs.currentRun")}
            </Button>
          ) : null}
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void logs.refetch()}
            disabled={logs.isFetching}
          >
            <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
            {t("logs.refresh")}
          </Button>
        </div>
      </div>
    )
  }
  return (
    <LogView
      lines={logs.data.lines}
      {...props}
      status={
        <Button
          variant="ghost"
          size="xs"
          onClick={() => void logs.refetch()}
          disabled={logs.isFetching}
        >
          <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
          {t("logs.refresh")}
        </Button>
      }
    />
  )
}

const Loading = () => (
  <div className="flex flex-1 p-3">
    <Skeleton className="min-h-80 flex-1" />
  </div>
)

const Failed = ({ problem }: { problem: ReturnType<typeof toProblem> }) => (
  <div className="flex-1 p-4">
    <Problem problem={problem} />
  </div>
)

function HistoryRefused({ error, via }: { error: Schemas.Status; via: Schemas.HistoryVia }) {
  const t = useT()
  return (
    <div className="p-4" data-log-history="refused">
      <Refused
        refusal="unreadable"
        what={t("logs.whatHistory")}
        missing={[`get ${resourceOf(error)}`]}
      >
        <p className="type-meta text-muted-foreground">{t(HISTORY_HINTS[via])}</p>
      </Refused>
    </div>
  )
}

const HISTORY_HINTS = {
  "zeabur-proxy": "logs.historyRoles",
  "service-proxy": "logs.historyProxyHint",
} as const

function History({
  project,
  service,
  time,
  during,
  container,
  ...props
}: {
  project: string
  service: Pick<Service, "kind" | "name">
  time: { range: Schemas.PrometheusRange } | { from: string; to: string }
  during?: [from: number, to: number]
  container: string | undefined
} & LogLook) {
  const t = useT()
  const history = useQuery(logHistoryQuery(project, service.kind, service.name, time, container))
  if (history.isPending) return <Loading />
  if (history.isError) return <Failed problem={toProblem(history.error)} />
  const data = history.data
  const refresh = (
    <Button
      variant="ghost"
      size="xs"
      onClick={() => void history.refetch()}
      disabled={history.isFetching}
    >
      <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
      {t("logs.refresh")}
    </Button>
  )
  if ("error" in data.lines) {
    const { error } = data.lines
    if (isNotInstalled(error))
      return (
        <Empty className="flex-1" data-log-history="not-installed">
          <EmptyHeader>
            <EmptyTitle>{t("logs.historyNotInstalled")}</EmptyTitle>
            <EmptyDescription>{t("logs.historyNotInstalledBody")}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      )
    if (isRefused(error)) return <HistoryRefused error={error} via={data.source.via} />
    return (
      <Empty className="flex-1" data-log-history="failed">
        <EmptyHeader>
          <EmptyTitle>{t("logs.historyUnavailable")}</EmptyTitle>
          <EmptyDescription>
            <span className="font-mono" translate="no">
              {error.message}
            </span>
          </EmptyDescription>
        </EmptyHeader>
        {refresh}
      </Empty>
    )
  }
  const lines = data.lines.items
  const prefix = `${service.name}-`
  return (
    <LogView
      lines={lines.map((line) => `${line.writtenAt} ${line.message}`)}
      sources={lines.map((line) =>
        line.pod.startsWith(prefix) ? line.pod.slice(prefix.length) : line.pod,
      )}
      {...props}
      during={during}
      status={
        <output className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
          {data.truncated ? t("logs.historyLatest", data.limit) : null}
          {refresh}
        </output>
      }
    />
  )
}

/** The replica went away between the list and its log; the list's next poll picks another. */
function Gone({ pod }: { pod: string }) {
  const t = useT()
  return (
    <p
      role="status"
      className="flex flex-1 items-center justify-center p-8 text-center text-sm text-secondary"
    >
      {t("logs.gone", pod)}
    </p>
  )
}

function Followed(props: { url: string; pod: string } & LogLook) {
  const [attempt, setAttempt] = useState(0)
  return <Stream key={attempt} {...props} onResume={() => setAttempt((n) => n + 1)} />
}

function Stream({
  url,
  pod,
  onResume,
  ...props
}: { url: string; pod: string; onResume: () => void } & LogLook) {
  const t = useT()
  const stream = useLogStream(url)
  if (stream.problem?.status === 404 && !stream.problem.unavailableLog) return <Gone pod={pod} />
  return (
    <>
      {stream.problem ? (
        <div className="border-b border-main p-3">
          <Problem problem={stream.problem} />
        </div>
      ) : null}
      <LogView
        lines={stream.lines}
        {...props}
        status={
          <output className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
            {stream.ended ? (
              <>
                <StatusDot health="idle" />
                {t("logs.ended")}
                {stream.endedAt ? <Ago iso={stream.endedAt} /> : null}
                <Button variant="ghost" size="xs" onClick={onResume}>
                  <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
                  {t("logs.resume")}
                </Button>
              </>
            ) : !stream.open ? (
              <>
                <Spinner />
                {t("logs.connecting")}
              </>
            ) : (
              <>
                <span
                  className="size-2 rounded-full bg-ok motion-safe:animate-pulse"
                  aria-hidden="true"
                />
                {t("logs.following")}
              </>
            )}
          </output>
        }
      />
    </>
  )
}
