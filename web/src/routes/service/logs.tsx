// A replica's log, or what the log store kept, in one frame with its toolbar.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useRef, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import ArticleIcon from "~icons/ph/article"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import WarningIcon from "~icons/ph/warning"

import { toProblem, type Schemas, isUnread } from "@/api/client"
import { followUrl, logHistoryQuery, logsQuery, type LogOptions } from "@/api/queries"
import { Ago } from "@/components/bits"
import { EmptyPage } from "@/components/empty-page"
import { Problem } from "@/components/problem"
import { Refused } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { HistoryOff } from "@/routes/service/history-off"
import { isNotInstalled, isRefused, resourceOf } from "@/lib/status"
import { around, type AroundRequest } from "@/model/request-log"
import { failedBefore, logContainers, worstPod, type Pod, type Service } from "@/model/service"
import { ComponentAction } from "@/routes/service/component-action"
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
  type LiveRun,
  type LogSource,
  type Run,
} from "@/routes/service/log-toolbar"
import { LogView, type Level, type LogLook } from "@/routes/service/log-view"
import { Button } from "@zeabur-oss/design-system/components/button"
import { FilterField } from "@/components/filter-field"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"

/** The run of a replica that shows. Until the person chooses one it is the run with the error, so
 * for a replica that keeps crashing the one before its last restart; a restart while they read
 * keeps the run. */
function useRun(pod: Pod, container: string | undefined, asked: boolean | undefined): LiveRun {
  const key = `${pod.name} ${container ?? ""}`
  const [opened, setOpened] = useState({ key, previous: failedBefore(pod, container) })
  if (opened.key !== key) setOpened({ key, previous: failedBefore(pod, container) })
  return (asked ?? opened.previous) ? "previous" : "current"
}

/** The range of saved logs chosen in place of a run, until a link asks for a run. */
function useRange(asked?: boolean) {
  const [range, setRange] = useState<Schemas.PrometheusRange>()
  const [was, setWas] = useState(asked)
  if (asked !== was) {
    setWas(asked)
    if (asked !== undefined) setRange(undefined)
  }
  return [range, setRange] as const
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
  const { source, request, onPreviousChange } = props
  const pod = source.pods.find((p) => p.name === props.pod) ?? worstPod(source)
  const [range, setRange] = useRange(props.previous)
  const { look, toolbar } = useToolbar(source, pod, props.container, props.picker)
  const frame = {
    project: props.project,
    look,
    toolbar,
    onRun: (run: Run) => {
      setRange(isLive(run) ? undefined : run)
      onPreviousChange(isLive(run) ? run === "previous" : undefined)
    },
  }
  const replica = !pod ? (
    <NoPods picker={props.picker} />
  ) : (
    <ReplicaLogs
      {...frame}
      source={source}
      pod={pod}
      asked={props.pod}
      previous={props.previous}
      onPodChange={props.onPodChange}
    />
  )
  if (source.history && (request || range)) {
    return (
      <SavedLogs
        {...frame}
        service={source.history}
        request={request}
        range={range}
        replica={replica}
      />
    )
  }
  return replica
}

function NoPods({ picker }: { picker?: ReactNode }) {
  const t = useT()
  return (
    <Frame>
      {picker ? <div className="border-b border-main p-3">{picker}</div> : null}
      <EmptyPage icon={ArticleIcon} title={t("logs.noPods")} text={t("logs.noPodsBody")} framed />
    </Frame>
  )
}

function useContainer(source: LogSource, pod: Pod | undefined, asked?: string) {
  const containers = pod ? logContainers(pod, source.containers) : source.containers
  const [picked = asked, setContainer] = useState<string>()
  const container = picked && containers.includes(picked) ? picked : containers[0]
  return { containers, container, setContainer }
}

interface Toolbar {
  look: LogLook
  toolbar: {
    /** The container shown, and the one to ask for: none when there is only one. */
    container?: string
    asked?: string
    follow: boolean
    row: (parts: {
      whose: ReactNode
      time: ReactNode
      canFollow?: boolean
      file: string[]
    }) => ReactNode
  }
}

/** What the person chose in the toolbar, which stays from one run to the next. */
function useToolbar(
  source: LogSource,
  pod: Pod | undefined,
  asked: string | undefined,
  picker: ReactNode,
): Toolbar {
  const { containers, container, setContainer } = useContainer(source, pod, asked)
  const [follow, setFollow] = useState(false)
  const [filter, setFilter] = useState("")
  const [level, setLevel] = useState<Level>("all")
  const [timestamps, setTimestamps] = useState(true)
  const [wrap, setWrap] = useState(true)
  const linesRef = useRef<string[]>(undefined)
  const { shell } = source
  return {
    look: {
      filter,
      level,
      onLevel: setLevel,
      onShowAll: () => {
        setFilter("")
        setLevel("all")
      },
      wrap,
      timestamps,
      linesRef,
    },
    toolbar: {
      container,
      asked: containers.length > 1 ? container : undefined,
      follow,
      row: ({ whose, time, canFollow, file }) => (
        <div className="flex flex-wrap items-center gap-2 border-b border-main p-3">
          {picker}
          {whose}
          <ContainerPicker names={containers} chosen={container} onChange={setContainer} />
          {time}
          <LogFilter value={filter} onChange={setFilter} />
          {canFollow ? <FollowToggle on={follow} onChange={setFollow} /> : null}
          <LogOptionsMenu
            timestamps={timestamps}
            onTimestamps={setTimestamps}
            wrap={wrap}
            onWrap={setWrap}
            hasLines={() => linesRef.current !== undefined}
            onDownload={() => save(`${file.join("-")}.log`, linesRef.current ?? [])}
            onShell={shell && pod && (() => shell(pod.name, container))}
          />
        </div>
      ),
    },
  }
}

interface FrameProps extends Toolbar {
  project: string
  onRun: (run: Run) => void
}

function Frame({ children }: { children: ReactNode }) {
  return (
    <div className="flex min-h-105 flex-1 flex-col overflow-hidden rounded-xl border border-v2-border bg-card">
      {children}
    </div>
  )
}

/** The log of one replica's run, once or as it is written. */
function ReplicaLogs({
  project,
  look,
  toolbar,
  onRun,
  source,
  pod,
  asked,
  previous,
  onPodChange,
}: FrameProps & {
  source: LogSource
  pod: Pod
  asked?: string
  previous?: boolean
  onPodChange: (pod: string) => void
}) {
  const run = useRun(pod, toolbar.container, previous)
  const runs = useRuns(!!source.history)
  const options: LogOptions = {
    container: toolbar.asked,
    tailLines: 1000,
    previous: run === "previous",
    timestamps: true,
  }
  const url = followUrl(project, pod.name, options)
  return (
    <Frame>
      {toolbar.row({
        whose: <PodPicker source={source} pod={pod} onPodChange={onPodChange} />,
        time: <RunPicker run={run} runs={runs} onChange={onRun} />,
        canFollow: run === "current",
        file: [pod.name, toolbar.container ?? ""].filter(Boolean),
      })}
      <Replaced asked={asked} pod={pod} />
      {toolbar.follow && run === "current" ? (
        <Followed key={url} url={url} pod={pod.name} {...look} />
      ) : (
        <Snapshot
          project={project}
          pod={pod.name}
          options={options}
          onCurrentRun={() => onRun("current")}
          {...look}
        />
      )}
    </Frame>
  )
}

const savedTime = (range: Schemas.PrometheusRange, request?: AroundRequest) =>
  request ? around(request) : { range }

/** What the log store kept of every replica, also of those that are gone: a range up to now, or
 * the time around a request. */
function SavedLogs({
  project,
  look,
  toolbar,
  onRun,
  service,
  request,
  range = "1h",
  replica,
}: FrameProps & {
  replica: ReactNode
  service: Pick<Service, "kind" | "name">
  request?: AroundRequest
  range?: Schemas.PrometheusRange
}) {
  const t = useT()
  const runs = useRuns(true)
  const time = savedTime(range, request)
  const history = useQuery(
    logHistoryQuery(project, service.kind, service.name, time, toolbar.asked),
  )
  if (history.data?.historyUnavailable === "disabled-by-admin")
    return <HistoryOff>{replica}</HistoryOff>
  const file = [service.name, toolbar.container ?? "", request ? "request" : range]
  return (
    <Frame>
      {toolbar.row({
        whose: (
          <span className="px-2 text-sm text-secondary" title={t("logs.historyHint")}>
            {t("logs.everyReplica")}
          </span>
        ),
        time: request ? (
          <AroundPicker request={request} runs={runs} onLeave={onRun} />
        ) : (
          <RunPicker run={range} runs={runs} onChange={onRun} />
        ),
        file: file.filter(Boolean),
      })}
      {request ? <AroundNote request={request} /> : null}
      <History
        key={request?.startedAt}
        history={history}
        service={service}
        during={request && [Date.parse(request.startedAt), Date.parse(request.endedAt)]}
        {...look}
      />
    </Frame>
  )
}

function LogFilter({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const t = useT()
  return (
    <FilterField
      wide
      value={value}
      onChange={onChange}
      label={t("logs.filter")}
      title={t("logs.filterHint")}
      className="min-w-40 flex-1"
    />
  )
}

/** Says that the replica a link named gave way to another. */
function Replaced({ asked, pod }: { asked?: string; pod: Pod }) {
  const t = useT()
  if (!asked || asked === pod.name) return null
  return (
    <p role="status" className="border-b border-main px-3 py-2 text-sm text-secondary">
      {t("logs.replaced", asked, pod.name)}
    </p>
  )
}

function save(name: string, lines: string[]) {
  const href = URL.createObjectURL(new Blob([lines.join("\n")], { type: "text/plain" }))
  const a = document.createElement("a")
  a.href = href
  a.download = name
  a.click()
  window.setTimeout(() => URL.revokeObjectURL(href), 1000)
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
  if (isUnread(logs)) {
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
  "project-member": "logs.historyRoles",
  "service-proxy": "logs.historyProxyHint",
} as const

function History({
  history,
  service,
  during,
  ...props
}: {
  history: UseQueryResult<Schemas.LogHistory>
  service: Pick<Service, "kind" | "name">
  during?: [from: number, to: number]
} & LogLook) {
  const t = useT()
  if (history.isPending) return <Loading />
  if (isUnread(history)) return <Failed problem={toProblem(history.error)} />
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
        <EmptyPage
          icon={ClockCounterClockwiseIcon}
          title={t("logs.historyNotInstalled")}
          text={t("logs.historyNotInstalledBody")}
          framed
        >
          <ComponentAction id="victoria-logs">{t("requests.installStore")}</ComponentAction>
        </EmptyPage>
      )
    if (isRefused(error)) return <HistoryRefused error={error} via={data.source.via} />
    return (
      <EmptyPage
        icon={WarningIcon}
        title={t(error.code === 400 ? "logs.queryRejected" : "logs.historyUnavailable")}
        text={
          <span className="font-mono" translate="no">
            {error.message}
          </span>
        }
        framed
      >
        {refresh}
      </EmptyPage>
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
