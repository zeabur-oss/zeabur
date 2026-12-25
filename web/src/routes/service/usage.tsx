import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import WarningIcon from "~icons/ph/warning"

import { historyQuery, usageQuery } from "@/api/queries"
import { Hint, Segmented } from "@/components/bits"
import { GroupRow } from "@/components/group"
import { Refused } from "@/components/refused"
import { useStorage } from "@/components/storage-class"
import {
  useVolumeFills,
  VolumeFullNote,
  VolumeUse,
  VolumeUseMissing,
} from "@/components/volume-use"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat as useFormat } from "@/lib/quantity"
import { resourceOf, unreadError, type ProviderState } from "@/lib/status"
import { shortPodName, type Service } from "@/model/service"
import { canGrow } from "@/model/storage"
import {
  colours,
  hasValues,
  historyState,
  measured,
  nearLimit,
  notesFor,
  podsAtEnd,
  ranges,
  replaced,
  seriesOf,
  sumUsage,
  templateAmounts,
  total,
  usageState,
  type HistoryState,
  type Measured,
  type Note,
  type Range,
  type ServiceMetrics,
  type Split,
  storeName,
} from "@/model/usage"
import { claimMounts, measuredBy } from "@/model/volume-use"
import { ComponentAction } from "@/routes/service/component-action"
import { RangeEnds, Requests, useRequests } from "@/routes/service/requests"
import { Trend, TrendCard } from "@/routes/service/trend"
import type { TrendGuide } from "@/routes/service/trend-mark"
import { UsageBar } from "@/routes/service/usage-bar"
import { ReplicaTable } from "@/routes/service/usage-replicas"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Container } from "@zeabur-oss/design-system/components/container"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

const route = getRouteApi("/projects/$project/services/$kind/$name")

const VIA_HINTS = {
  "zeabur-proxy": { refused: "usage.memberHint", tenancy: "usage.memberTenancyHint" },
  "service-proxy": { refused: "usage.proxyHint", tenancy: "usage.tenancyHint" },
} as const

const metrics = ["cpu", "memory"] as const
type Metric = (typeof metrics)[number]

type Unmeasured = Exclude<ProviderState, "installed">

type NotedRow = { row: Measured; notes: Note[] }

/** What metrics-server measured last, with each replica's notes. */
function useLive(project: string, service: Service) {
  const usage = useQuery(usageQuery(project))
  const { data } = usage
  const { requests, limits } = templateAmounts(service)
  const state = usageState(usage)
  const rows: NotedRow[] = measured(service, data).map((row) => ({
    row,
    notes: notesFor(row, requests, limits),
  }))
  return { state, rows, sum: sumUsage(rows.map(({ row }) => row)) }
}
type Live = ReturnType<typeof useLive>

interface Past {
  state: HistoryState
  data?: ServiceMetrics
  range: Range
  split: Split
}

/** Requests, then CPU and memory now and over time, with what is reserved, the maximum and the
 * restarts, then the volumes and each replica. */
export function ServiceUsage({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const { range = "1h", split = "replica" } = route.useSearch()
  const history = useQuery(historyQuery(project, service.kind, service.name, range))
  const live = useLive(project, service)
  const past: Past = {
    state: historyState(history.data, history.isError),
    data: history.data,
    range,
    split,
  }
  const shown = past.state !== "not-installed" && past.state !== "refused"
  // Traefik sends requests to Kubernetes Services, so a worker without one gets none.
  const traffic = shown && service.endpointNames.length > 0
  const requests = useRequests(project, service, range, traffic)
  if (past.state === "not-installed" && live.state && live.state !== "installed")
    return (
      <div className="flex flex-col gap-5">
        <MemoryWarning project={project} service={service} rows={live.rows} />
        <NoLive state={live.state} service={service} />
        <Volumes project={project} service={service} />
      </div>
    )
  return (
    <div className="flex flex-col gap-5">
      <MemoryWarning project={project} service={service} rows={live.rows} />
      {shown ? (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <RangeControl range={range} />
          {traffic ? null : <SplitControl service={service} past={past} />}
        </div>
      ) : null}
      {traffic ? (
        <>
          <Requests
            project={project}
            service={service}
            requests={requests}
            restarts={past.data?.restarts}
            sayUnreadable={past.state === "installed" || past.state === "empty"}
          />
          <div className="flex justify-end empty:hidden">
            <SplitControl service={service} past={past} />
          </div>
        </>
      ) : null}
      <div className="grid grid-cols-1 gap-5 xl:grid-cols-2">
        {metrics.map((metric) => (
          <MetricCard key={metric} metric={metric} service={service} live={live} past={past} />
        ))}
      </div>
      <Volumes project={project} service={service} />
      <Replicas service={service} live={live} />
      <HistoryMissing service={service} past={past} />
      <div className="flex flex-col gap-1 type-meta text-secondary empty:hidden">
        {requests.state === "counted" ? <p>{t("usage.requestsSource")}</p> : null}
        <Sources live={live} past={past} />
      </div>
    </div>
  )
}

/** A replica that ran out of memory, or else the one closest to it. */
function MemoryWarning({
  project,
  service,
  rows,
}: {
  project: string
  service: Service
  rows: NotedRow[]
}) {
  const t = useT()
  const f = useFormat()
  const limit = templateAmounts(service).limits.memory
  const stopped = rows.filter(({ notes }) => notes.some((note) => note.kind === "oom"))
  const [fullest] = rows
    .map(({ row }) => row)
    .filter((row) => nearLimit(row.memory, limit))
    .toSorted((a, b) => (b.memory ?? 0) - (a.memory ?? 0))
  const text = () => {
    if (stopped.length > 1) return t("usage.outOfMemoryMany", stopped.length)
    if (stopped[0]) return t("usage.outOfMemoryOne", stopped[0].row.pod.name)
    if (fullest?.memory && limit)
      return t("usage.nearMax", fullest.pod.name, f.percent(fullest.memory / limit))
    return undefined
  }
  const warning = text()
  if (!warning) return null
  return (
    <Alert variant="warn">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>
        {warning}{" "}
        <Link {...serviceLink(project, service, { tab: "compute" })}>{t("usage.changeMax")}</Link>
      </AlertDescription>
    </Alert>
  )
}

function useSetSearch() {
  const navigate = route.useNavigate()
  return (patch: { range?: Range; split?: Split }) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
}

function RangeControl({ range }: { range: Range }) {
  const t = useT()
  const set = useSetSearch()
  return (
    <Segmented
      label={t("usage.range")}
      value={range}
      onChange={(value) => set({ range: value === "1h" ? undefined : value })}
      options={ranges.map((r) => ({ value: r, label: t(`usage.range.${r}`) }))}
    />
  )
}

/** Whether CPU and memory have a line per replica or their sum. Requests are counted per service. */
function SplitControl({ service, past }: { service: Service; past: Past }) {
  const t = useT()
  const set = useSetSearch()
  const drawn = past.data ? seriesOf(past.data).memory.length : 0
  const splits =
    (past.state === "loading" || past.state === "installed") &&
    (past.split === "total" || Math.max(service.pods.length, drawn) > 1)
  if (!splits) return null
  return (
    <Segmented
      label={t("usage.split")}
      value={past.split}
      onChange={(value) => set({ split: value === "replica" ? undefined : value })}
      options={[
        { value: "replica", label: t("usage.perReplica") },
        { value: "total", label: t("usage.total") },
      ]}
    />
  )
}

const useMetricFormat = (metric: Metric) => {
  const f = useFormat()
  return metric === "cpu"
    ? { value: f.cpu, tick: f.coresExact, unit: 1 }
    : { value: f.memory, tick: f.memory, unit: 2 ** 20 }
}

function MetricCard({
  metric,
  service,
  live,
  past,
}: {
  metric: Metric
  service: Service
  live: Live
  past: Past
}) {
  const t = useT()
  const { value } = useMetricFormat(metric)
  const { requests, limits } = templateAmounts(service)
  const replicas = service.pods.length
  const used = live.sum[metric]
  // What was measured is compared with what those replicas reserve: one without a sample adds
  // neither.
  const counted = Math.max(live.sum.pods || replicas, 1)
  const times = (amount?: number) => (amount === undefined ? undefined : amount * counted)
  const limit = times(limits[metric])
  const note = [useCountNote(live, replicas), useMaxNote(metric, used, limit)]
    .filter(Boolean)
    .join(t("common.sep"))
  const pending = live.state === undefined && replicas > 0
  const figure = used === undefined ? undefined : value(used)
  const body = () => {
    if (past.state === "loading") return <Skeleton className="h-44 w-full" />
    if (past.state === "installed" && past.data)
      return (
        <MetricTrend metric={metric} service={service} history={past.data} split={past.split} />
      )
    return <Room metric={metric} used={used} request={times(requests[metric])} limit={limit} />
  }
  return (
    <TrendCard
      title={t(`resources.${metric}`)}
      figure={pending ? <Skeleton className="inline-block h-5 w-16" /> : figure}
      note={note}
    >
      {body()}
    </TrendCard>
  )
}

/** How many replicas the figure adds up. */
function useCountNote({ state, sum }: Live, replicas: number) {
  const t = useT()
  if (state === "installed" && sum.pods < replicas) return t("usage.sampledOf", sum.pods, replicas)
  return replicas > 1 ? t("usage.together", replicas) : undefined
}

function useMaxNote(metric: Metric, used?: number, limit?: number) {
  const t = useT()
  const { value } = useMetricFormat(metric)
  const { percent } = useFormat()
  if (!limit) return t("usage.noMax")
  if (used === undefined) return t("usage.maxWord", value(limit))
  return t("usage.shareOfMax", percent(used / limit), value(limit))
}

/** Without history: the use as a bar that ends at the maximum, with a tick at what is reserved. */
function Room({
  metric,
  used,
  request,
  limit,
}: {
  metric: Metric
  used?: number
  request?: number
  limit?: number
}) {
  const t = useT()
  const { value } = useMetricFormat(metric)
  const reserved =
    request === undefined ? t("usage.noReserved") : t("usage.reservedWord", value(request))
  const label = [
    t(`resources.${metric}`),
    used === undefined ? undefined : t("usage.usedWord", value(used)),
    reserved,
    limit === undefined ? t("usage.noMax") : t("usage.maxWord", value(limit)),
  ]
  return (
    <div className="flex flex-col gap-2">
      <UsageBar
        used={used}
        request={request}
        limit={limit}
        label={label.filter(Boolean).join(t("common.sep"))}
      />
      <span className="flex items-center gap-1.5 type-meta text-secondary tabular-nums">
        {request === undefined ? null : (
          <span aria-hidden="true" className="h-2.5 w-0.5 bg-foreground" />
        )}
        {reserved}
      </span>
    </div>
  )
}

function MetricTrend({
  metric,
  service,
  history,
  split,
}: {
  metric: Metric
  service: Service
  history: ServiceMetrics
  split: Split
}) {
  const t = useT()
  const { value, tick, unit } = useMetricFormat(metric)
  const all = seriesOf(history)
  const series = all[metric]
  const long = t(`usage.rangeLong.${history.range}`)
  if (!hasValues(series))
    return <p className="type-body text-secondary">{t("usage.noSeries", service.name, long)}</p>

  const gone = replaced(series, service)
  const strokes = colours(series, gone)
  const lines =
    split === "total"
      ? [
          {
            id: "total",
            name: t("usage.total"),
            values: total(series).values,
            colour: "var(--progress)",
          },
        ]
      : series.map(({ pod, values }, i) => ({
          id: pod,
          name: shortPodName(service, { name: pod }),
          values,
          colour: strokes[i] ?? "var(--chart-5)",
          past: gone.has(pod),
        }))
  const { requests, limits } = templateAmounts(service)
  const each = split === "replica" && service.pods.length > 1
  const guide = (kind: TrendGuide["kind"], amount?: number): TrendGuide[] => {
    if (amount === undefined) return []
    const line = split === "total" ? amount * Math.max(podsAtEnd(series), 1) : amount
    return [
      { kind, value: line, text: t(each ? `usage.${kind}Each` : `usage.${kind}Word`, value(line)) },
    ]
  }
  return (
    <Trend
      times={all.times}
      lines={lines}
      guides={[...guide("max", limits[metric]), ...guide("reserved", requests[metric])]}
      marks={(history.restarts ?? []).map((r) => ({
        id: r.pod,
        at: r.at,
        kind: r.oomKilled ? "oom" : "restart",
      }))}
      format={value}
      tick={tick}
      unit={unit}
      label={t("usage.chartLabel", t(`resources.${metric}`), long)}
    />
  )
}

/** How full each volume the service mounts is, or why that is not shown. */
function Volumes({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const mounts = claimMounts(service)
  const storage = useStorage(project)
  const volumes = useVolumeFills(
    project,
    service,
    mounts.map(({ mount }) => measuredBy(mount)),
  )
  const filled = mounts.flatMap(({ mount }) => {
    const fill = volumes.fill(measuredBy(mount))
    return fill
      ? [{ path: mount.mountPath, fill, grows: canGrow(storage, mount.storageClass) }]
      : []
  })
  if (filled.length === 0 && !volumes.missing) return null
  return (
    <Container title={t("storage.title")} aria-label={t("storage.title")}>
      <div className="flex flex-col gap-3">
        {filled.length > 0 ? (
          <ul className="grid grid-cols-1 gap-x-8 gap-y-4 md:grid-cols-2">
            {filled.map(({ path, fill, grows }) => (
              <li key={path} className="flex min-w-0 flex-col gap-1">
                <span className="truncate font-mono type-body" translate="no" title={path}>
                  {path}
                </span>
                <VolumeUse fill={fill} />
                <VolumeFullNote fill={fill} grows={grows} />
              </li>
            ))}
          </ul>
        ) : null}
        <VolumeUseMissing reason={volumes.missing} />
      </div>
    </Container>
  )
}

/** Each replica's current use, or why it is not known. One replica without a note says nothing
 * the cards do not. */
function Replicas({ service, live }: { service: Service; live: Live }) {
  const t = useT()
  const { requests, limits } = templateAmounts(service)
  if (live.state === undefined) return null
  if (live.state === "installed") {
    if (live.rows.length < 2 && live.rows.every(({ notes }) => notes.length === 0)) return null
    return (
      <Container
        title={t("pod.pods")}
        aria-label={t("pod.pods")}
        variant="list"
        contentClassName="overflow-x-auto"
      >
        <ReplicaTable service={service} rows={live.rows} requests={requests} limits={limits} />
      </Container>
    )
  }
  return <NoLive state={live.state} service={service} />
}

function NoLive({ state, service }: { state: Unmeasured; service: Service }) {
  return (
    <>
      <LiveMissing state={state} />
      <Reserved service={service} />
    </>
  )
}

/** What each replica reserves and may use, which is known without a measurement. */
function Reserved({ service }: { service: Service }) {
  const t = useT()
  const { requests, limits } = templateAmounts(service)
  return (
    <Container
      variant="list"
      title={t("usage.eachReplica", service.pods.length)}
      aria-label={t("usage.eachReplica", service.pods.length)}
    >
      {metrics.map((metric) => (
        <ReservedRow
          key={metric}
          metric={metric}
          request={requests[metric]}
          limit={limits[metric]}
        />
      ))}
    </Container>
  )
}

function ReservedRow({
  metric,
  request,
  limit,
}: {
  metric: Metric
  request?: number
  limit?: number
}) {
  const t = useT()
  const { value } = useMetricFormat(metric)
  return (
    <GroupRow title={t(`resources.${metric}`)}>
      <span className="text-right text-sm text-secondary tabular-nums">
        {request === undefined ? t("usage.noReserved") : t("usage.reservedWord", value(request))}
        {t("common.sep")}
        {limit === undefined ? t("usage.noMax") : t("usage.maxWord", value(limit))}
      </span>
    </GroupRow>
  )
}

/** Why there is no live usage, and the one next step. */
function LiveMissing({ state }: { state: Unmeasured }) {
  const t = useT()
  if (state === "refused")
    return (
      <Refused
        refusal="unreadable"
        what={t("usage.whatLive")}
        missing={["list pods.metrics.k8s.io"]}
      />
    )
  const missing = state === "not-installed"
  return (
    <Empty variant="outline" size="inline" className="max-sm:flex-col max-sm:items-start">
      <EmptyHeader>
        <EmptyTitle>{t(`usage.why.${state}`)}</EmptyTitle>
        <EmptyDescription>
          {t(missing ? "usage.whatMetricsServer" : "usage.stillRuns")}
        </EmptyDescription>
      </EmptyHeader>
      <ComponentAction id="metrics-server" ask={t(missing ? "usage.askInstall" : "usage.askLook")}>
        {t(missing ? "usage.installMetricsServer" : "usage.viewComponent")}
      </ComponentAction>
    </Empty>
  )
}

/** Why the cards have no chart. */
function HistoryMissing({ service, past }: { service: Service; past: Past }) {
  const t = useT()
  if (past.state === "loading" || past.state === "installed") return null
  return (
    <Container title={t("usage.history")} aria-label={t("usage.history")}>
      <HistoryReason state={past.state} service={service} past={past} />
    </Container>
  )
}

function HistoryReason({
  state,
  service,
  past,
}: {
  state: Exclude<HistoryState, "loading" | "installed">
  service: Service
  past: Past
}) {
  const t = useT()
  switch (state) {
    case "not-installed":
      return <NoStore looked={past.data?.source.service} />
    case "refused":
      return <HistoryRefused history={past.data} />
    case "failed":
      return <Reason text={t("usage.storeUnavailable")}>{storeAnswer(past.data)}</Reason>
    case "empty":
      return (
        <Reason text={t("usage.noSeries", service.name, t(`usage.rangeLong.${past.range}`))}>
          {past.range === "7d" && past.data ? (
            <RangeEnds at={past.data.end} />
          ) : (
            t("usage.noSeriesHint")
          )}
        </Reason>
      )
  }
}

/** What the store answered instead of samples; nothing when Zeabur itself did not answer. */
function storeAnswer(history?: ServiceMetrics) {
  const error = unreadError(history?.samples)
  return history && error ? (
    <span className="font-mono" translate="no">
      {history.source.service}: {error.message}
    </span>
  ) : undefined
}

function NoStore({ looked }: { looked?: string }) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-col gap-0.5">
        <p className="flex items-center gap-1.5 type-body font-medium text-main">
          {t("usage.needsStore")}
          {looked ? (
            <Hint label={t("usage.history")}>{t("usage.needsStoreHint", looked)}</Hint>
          ) : null}
        </p>
        <p className="type-body text-secondary">{t("usage.needsStoreWhat")}</p>
      </div>
      <ComponentAction
        id="victoria-metrics"
        beside={
          <Link
            to="/cluster/settings"
            hash="settings-metrics-store"
            className={buttonVariants({ variant: "ghost", size: "sm" })}
          >
            {t("usage.chooseStore")}
          </Link>
        }
      >
        {t("usage.installVm")}
      </ComponentAction>
    </div>
  )
}

function HistoryRefused({ history }: { history?: ServiceMetrics }) {
  const t = useT()
  const error = unreadError(history?.samples)
  return (
    <Refused
      refusal="unreadable"
      what={t("usage.whatHistory")}
      missing={error ? [`get ${resourceOf(error)}`] : []}
      line
    >
      {history ? (
        <p className="type-meta text-muted-foreground">
          {t(VIA_HINTS[history.source.via].refused)}
        </p>
      ) : null}
    </Refused>
  )
}

function Reason({ text, children }: { text: string; children: ReactNode }) {
  const t = useT()
  return (
    <p className="flex flex-wrap items-center gap-2 type-body text-secondary">
      {text}
      {children ? <Hint label={t("usage.history")}>{children}</Hint> : null}
    </p>
  )
}

/** Where the numbers come from. */
function Sources({ live, past }: { live: Live; past: Past }) {
  const t = useT()
  const history = past.state === "installed" ? past.data : undefined
  if (live.state !== "installed" && !history) return null
  return (
    <>
      {live.state === "installed" ? (
        <p className="flex items-center gap-1.5">
          {t("usage.liveSource")}
          <Hint label={t("usage.liveSource")}>{t("usage.liveHint")}</Hint>
        </p>
      ) : null}
      {history ? <HistorySource history={history} /> : null}
    </>
  )
}

function HistorySource({ history }: { history: ServiceMetrics }) {
  const t = useT()
  const { service, via } = history.source
  return (
    <>
      <p className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <span className="flex max-w-full min-w-0 items-baseline gap-1">
          {/* The space keeps "History is from <store>" one phrase in the text, which flex alone would not. */}
          <span className="shrink-0">{t("usage.source")}</span>{" "}
          <Tooltip content={service}>
            <button
              type="button"
              className="min-w-0 truncate rounded-sm underline decoration-dotted underline-offset-2"
              translate="no"
            >
              {storeName(service)}
              <span className="sr-only">{`${t("common.sep")}${service}`}</span>
            </button>
          </Tooltip>
        </span>
        <span className="inline-flex items-center gap-1.5">
          {history.step < 60
            ? t("usage.stepSeconds", history.step)
            : t("usage.stepMinutes", history.step / 60)}
          <Hint label={t("usage.tenancy")}>{t(VIA_HINTS[via].tenancy)}</Hint>
        </span>
      </p>
      {history.restarts ? null : (
        <p className="flex items-center gap-1.5">
          {t("usage.restartsUnknown")}
          <Hint label={t("usage.restartsUnknown")}>{t("usage.restartsUnknownHint")}</Hint>
        </p>
      )}
    </>
  )
}
