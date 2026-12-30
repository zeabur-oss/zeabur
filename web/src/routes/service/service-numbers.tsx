// The numbers of a service: what is read for them, and how each is written.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import * as z from "zod/mini"

import { isStatus, reading, shownData, type Schemas } from "@/api/client"
import {
  releasesQuery,
  requestsQuery,
  siteResponseQuery,
  taskRunsQuery,
  uptimeHistoryQuery,
  uptimeQuery,
  volumesQuery,
} from "@/api/queries"
import { useStorage } from "@/components/storage-class"
import { useAsOf } from "@/components/freshness"
import { useI18n, useT, type Translate } from "@/i18n"
import { capitalized, formatAgo, formatDayTime, formatDuration } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { isNotInstalled, isRefused, listItems, unreadError } from "@/lib/status"
import { persisted } from "@/lib/stores"
import { diskOf, type Disk } from "@/model/disk"
import {
  asksSite,
  isErrorPage,
  numbersOf,
  settled,
  type NumberFacts,
  type NumberId,
  type Slot,
} from "@/model/overview-numbers"
import { datedReleases } from "@/model/recent"
import { allFailed, lastMinutes, type ServiceRequests } from "@/model/requests"
import {
  hostUrl,
  isTask,
  replicaCounts,
  restartsOf,
  sitesOf,
  statusOf,
  type Network,
  type Service,
} from "@/model/service"
import { templateAmounts, type Range } from "@/model/usage"
import { checkEvents } from "@/model/uptime"
import { claimMounts, volumeFill } from "@/model/volume-use"
import { AmountChart, useAmounts, useAmountWords, useHasPast } from "@/routes/service/amounts"
import { useCheckTrend } from "@/routes/service/check-words"
import { useScaling } from "@/routes/service/event-scaling"
import { ChartRoom, NumbersBlock, type Figure } from "@/routes/service/numbers"
import { useReleaseWords } from "@/routes/service/release-words"
import { useDuration } from "@/routes/service/request-format"
import { useRequestFormat, useRequestTrends } from "@/routes/service/request-trends"
import { RunBars, usualSeconds, useSeconds } from "@/routes/service/task-runs"
import { Trend } from "@/routes/service/trend"
import type { TrendMoment } from "@/routes/service/trend-mark"
import { useKept } from "@/routes/service/use-kept"

/** Whether the last public service had a chart, so that the next one keeps its room meanwhile. */
const hadChart = persisted("zeabur.overview.chart", z.boolean(), true)

export type Facts = ReturnType<typeof useFacts>

export function ServiceNumbers({
  project,
  service,
  facts,
  children,
}: {
  project: string
  service: Service
  facts: Facts
  /** Rows above the numbers. */
  children?: ReactNode
}) {
  const figures = useFigures(project, service, facts)
  const { slots, failing } = facts
  const lead = slots?.[0]
  const site = lead === "requests" || (lead === "responseTime" && facts.check.found !== undefined)
  if (facts.domain && slots && !slots.includes(undefined) && hadChart.get() !== site)
    hadChart.set(site)
  const shown = (): NumberId | undefined => {
    if (lead === "requests") return failing ? "errorRate" : "requests"
    return site || lead === "lastRun" ? lead : undefined
  }
  return (
    <NumbersBlock
      figures={slots?.map((id) => (id ? figures(id) : undefined))}
      shown={shown()}
      chartRoom={service.schedule != null || (facts.domain && hadChart.get())}
    >
      {children}
    </NumbersBlock>
  )
}

/** The deployments of the service, for the time axis of a chart. */
function useMoments(project: string, service: Service): TrendMoment[] {
  const t = useT()
  const words = useReleaseWords()
  const releases = useQuery({
    ...releasesQuery(project, service.kind, service.name),
    enabled: !isTask(service.kind),
  })
  return datedReleases(shownData(releases)?.items ?? []).map(({ release, at }) => ({
    id: release.name,
    at,
    text: words(release) ?? t("recent.deployed"),
    short: t("recent.deployed"),
  }))
}

/** What the person may not read, or nothing collects, is as if it did not exist. */
const isAbsent = (error: Schemas.Status | null | undefined) =>
  isNotInstalled(error) || isRefused(error)

function useRequestFacts(project: string, service: Service, range: Range, enabled: boolean) {
  const query = useQuery({
    ...requestsQuery(project, service.kind, service.name, range),
    enabled,
    placeholderData: (before) => before,
  })
  const kept = useKept<ServiceRequests>(query, ({ points }) => !unreadError(points))
  const state = (): NumberFacts["requests"] => {
    if (!enabled) return "none"
    if (kept.data)
      return listItems(kept.data.points)?.some((p) => p.requests > 0) ? "counted" : "none"
    if (query.data) return isAbsent(unreadError(query.data.points)) ? "none" : "unread"
    if (!query.isError) return "loading"
    return isStatus(query.error, 403) || isStatus(query.error, 404) ? "none" : "unread"
  }
  return { ...kept, state: state() }
}

/** The regular check of the first domain that has one, what it measured, and its last day. */
function useCheckFacts(project: string, urls: string[], enabled: boolean) {
  const uptime = useQuery(uptimeQuery(project, urls, enabled))
  const found = uptime.data?.domains.find(
    ({ check, measured }) => check && (measured?.duration != null || measured?.up != null),
  )
  const state: NumberFacts["check"] = !enabled
    ? "none"
    : found
      ? "measured"
      : uptime.isPending
        ? "loading"
        : "none"
  const history = useQuery(
    uptimeHistoryQuery(project, found?.url ?? "", "24h", found !== undefined),
  )
  return { found, state, at: uptime.dataUpdatedAt, history }
}

/** How full the disks are, by the metrics store. */
export function useFills(project: string, enabled: boolean) {
  const query = useQuery({ ...volumesQuery(project), enabled })
  const { data, since } = useKept(query, ({ volumes }) => !unreadError(volumes))
  const state = () => {
    if (!enabled) return "none"
    if (data) return "known"
    if (query.data) return isAbsent(unreadError(query.data.volumes)) ? "none" : "unread"
    return query.isError ? "unread" : "loading"
  }
  return { items: listItems(data?.volumes) ?? [], since, state: state() } as const
}

export type Fills = ReturnType<typeof useFills>

/** Whether there is something to say of a disk. */
export const diskState = ({ state }: Fills, disk?: Disk): NumberFacts["disk"] => {
  if (state === "loading") return "loading"
  return state === "unread" || disk?.fill || disk?.size ? "known" : "none"
}

/** How full the fullest disk of the service is, or how large its first one is. */
function useServiceDisk(project: string, service: Service, enabled: boolean) {
  const mounts = claimMounts(service).map(({ mount }) => mount)
  const reads = enabled && mounts.length > 0
  const fills = useFills(project, reads)
  const storage = useStorage(project, reads)
  const share = (disk: Disk) => disk.fill?.share ?? -1
  const [disk] = mounts
    .map((mount) => diskOf(storage, service, mount, volumeFill(fills.items, service, mount)))
    .toSorted((a, b) => share(b) - share(a))
  return { disk, fills, state: reads ? diskState(fills, disk) : "none" }
}

/** The rule that adds replicas by the length of a queue. */
function useQueue(project: string, service: Service) {
  const { rule, loading } = useScaling(project, service)
  const state = (): NumberFacts["queue"] => {
    if (loading) return "loading"
    if (!rule?.queue) return "none"
    if (service.replicas?.desired === 0) return "stopped"
    return rule.waiting == null ? "unmeasured" : "measured"
  }
  return { rule, state: state() }
}

/** The answer of the site to one request, sent only when nothing else measures it. */
function useSite(project: string, service: Service, known: Omit<NumberFacts, "site">) {
  const asks = asksSite({ ...known, site: "none" })
  const site = useQuery({
    ...siteResponseQuery(project, service.kind, service.name),
    enabled: asks,
  })
  const state = (): NumberFacts["site"] => {
    if (site.data?.status != null) return "answered"
    return asks && site.isPending ? "loading" : "none"
  }
  return { site, state: state() }
}

/** The numbers, which keep their places once they are known. */
export function useSettled(now: Slot[] | undefined) {
  const [slots, setSlots] = useState<Slot[]>()
  const next = settled(slots, now)
  if (next?.join() !== slots?.join()) setSlots(next)
  return next
}

/** Everything the numbers of a service are chosen from. */
export function useFacts(project: string, service: Service, network: Network) {
  const urls = sitesOf(network, service)
    .filter(({ host }) => !host.includes("*"))
    .map(hostUrl)
  const task = isTask(service.kind)
  const failing = statusOf(service).health === "fail"
  const range: Range = failing ? "1h" : "24h"
  const domain = !task && sitesOf(network, service).length > 0
  const requests = useRequestFacts(project, service, range, domain)
  const uncounted = domain && requests.state === "none"
  const check = useCheckFacts(project, urls, uncounted && urls.length > 0)
  const queue = useQueue(project, service)
  const volumes = useServiceDisk(project, service, !domain && !task && queue.state === "none")
  const amounts = useAmounts(project, service.pods, !task)
  const known: Omit<NumberFacts, "site"> = {
    of: service.schedule ? "schedule" : "service",
    domain,
    requests: requests.state,
    check: check.state,
    queue: queue.state,
    disk: volumes.state,
    usage: amounts.state,
  }
  const { site, state } = useSite(project, service, known)
  const now = numbersOf({ ...known, site: state })
  // A Job that no schedule runs has none of them.
  const slots = useSettled(task && !service.schedule ? [] : now)
  return {
    domain,
    failing,
    range,
    requests,
    check,
    site,
    rule: queue.rule,
    disk: volumes.disk,
    fills: volumes.fills,
    amounts,
    slots,
  }
}

/** Whether each number has its place and its final height. */
export const isSettled = ({ slots, check }: Facts) =>
  slots !== undefined && !slots.includes(undefined) && !(check.found && check.history.isPending)

/** Whether the numbers above already have this one. */
export const showsAbove = ({ slots }: Facts, id: NumberId) => slots?.includes(id) ?? false

/** Writes each number of a service. */
function useFigures(project: string, service: Service, facts: Facts) {
  const past = useAmountPast(project, service, facts)
  const requests = useRequestFigures(facts, useMoments(project, service))
  const site = useSiteFigure(facts)
  const replicas = useReplicaFigures(service, facts)
  const storage = useStorageFigure()
  const runs = useRunFigures(project, service)
  const counted = facts.slots?.[0] === "requests"
  const write: Record<NumberId, () => Figure> = {
    requests: () => requests("requests"),
    errorRate: () => requests("errorRate"),
    responseTime: () => (counted ? requests("responseTime") : site),
    waiting: () => replicas("waiting"),
    ready: () => replicas("ready"),
    restarts: () => replicas("restarts"),
    storage: () => storage(facts.disk, facts.fills),
    memory: () => past("memory"),
    cpu: () => past("cpu"),
    lastRun: () => runs("lastRun"),
    duration: () => runs("duration"),
    nextRun: () => runs("nextRun"),
  }
  return (id: NumberId) => write[id]()
}

function useAmountPast(project: string, service: Service, { slots, amounts, range, disk }: Facts) {
  const t = useT()
  const words = useAmountWords()
  const moments = useMoments(project, service)
  const workload = { kind: service.kind, name: service.name }
  const above = slots?.includes("memory") ?? false
  // The disk's use already tells that there is a metrics store.
  const store = disk?.fill !== undefined
  const has = useHasPast({ project, workload, range }, above && !disk) || store
  return (metric: "memory" | "cpu"): Figure => ({
    id: metric,
    label: t(`resources.${metric}`),
    ...(amounts.state === "loading"
      ? {}
      : words(metric, amounts, service.pods, templateAmounts(service).limits)),
    chart: has ? (
      <AmountChart
        project={project}
        workload={workload}
        range={range}
        metric={metric}
        moments={moments}
      />
    ) : undefined,
  })
}

function useRequestFigures({ requests, failing }: Facts, moments: TrendMoment[]) {
  const t = useT()
  const asOf = useAsOf()
  const f = useRequestFormat()
  const { data, since } = requests
  const labels = {
    requests: t("usage.requests"),
    errorRate: t("usage.errorRate"),
    responseTime: t("usage.latency"),
  }
  const lately = t("numbers.last", t("numbers.minutes", 5))
  type Words = Pick<Figure, "value" | "note" | "short" | "tone">
  // While it fails, the failures of now count, not those of the hour.
  const counted = (data: ServiceRequests) => {
    const recent = lastMinutes(data, 5)
    const now = failing && recent.requests > 0
    return { now, ...(now ? recent : totalOf(data)) }
  }
  const whole = (data: ServiceRequests) => t("numbers.last", t(`usage.rangeLong.${data.range}`))
  const errorRate = (data: ServiceRequests): Words => {
    const { now, requests: all, serverErrors } = counted(data)
    const failed = t("numbers.failed", f.number(serverErrors))
    return {
      value: all > 0 ? f.share(serverErrors / all) : "–",
      note: now ? t("common.clauses", [lately, failed]) : failed,
      short: now ? lately : undefined,
      tone: failing && serverErrors > 0 ? "fail" : undefined,
    }
  }
  const responseTime = (data: ServiceRequests): Words => {
    const { p95 } = data.latency
    const recent = counted(data)
    if (allFailed(recent)) return { value: "–", tone: "quiet", note: t("numbers.noneSucceeded") }
    return {
      value: p95 == null ? "–" : f.duration(p95),
      // The error rate beside it is then of the last minutes.
      note: recent.now
        ? t("common.clauses", [whole(data), t("usage.p95Note")])
        : t("usage.p95Note"),
      short: recent.now ? whole(data) : t("usage.p95"),
    }
  }
  const write = {
    requests: (data: ServiceRequests) => ({
      value: f.times(totalOf(data).requests),
      note: whole(data),
    }),
    errorRate,
    responseTime,
  }
  const unread = {
    value: t("numbers.unread"),
    tone: "quiet" as const,
    note: t("numbers.storeFailed"),
  }
  return (id: keyof typeof write): Figure => {
    const base = { id, label: labels[id] }
    if (!data) return requests.state === "unread" ? { ...base, ...unread } : base
    return {
      ...base,
      ...write[id](data),
      ...(since && { note: asOf(since), short: undefined }),
      chart: <RequestChart of={id} data={data} moments={moments} />,
    }
  }
}

const totalOf = ({ points }: ServiceRequests) =>
  (listItems(points) ?? []).reduce(
    (sum, p) => ({
      requests: sum.requests + p.requests,
      serverErrors: sum.serverErrors + p.serverErrors,
    }),
    { requests: 0, serverErrors: 0 },
  )

function RequestChart({
  of,
  data,
  moments,
}: {
  of: "requests" | "errorRate" | "responseTime"
  data: ServiceRequests
  moments: TrendMoment[]
}) {
  const t = useT()
  const f = useRequestFormat()
  const { requests, errorRate, latency } = useRequestTrends(data)
  if (of === "requests")
    return (
      <Trend
        {...requests}
        look="plain"
        moments={moments}
        topTick={(value) => t("numbers.perMinute", f.number(value))}
      />
    )
  if (of === "errorRate") return <Trend {...errorRate} look="plain" moments={moments} />
  const [p95] = latency.lines
  return (
    <Trend
      {...latency}
      look="plain"
      moments={moments}
      lines={p95 ? [{ ...p95, colour: "var(--progress)" }] : []}
    />
  )
}

/** Why the cluster has no response time for `url`. */
const notReachedHint = (t: Translate, url: string, failed?: Schemas.SiteFailure | null) =>
  failed === "unresolved"
    ? t("numbers.unresolved", new URL(url).hostname)
    : t("numbers.fromCluster", url)

/** What the answer of a site says: how long it took, or that visitors see an error page. */
function useAnswer() {
  const { t, locale } = useI18n()
  const duration = useDuration()
  const ago = (at: number) =>
    Date.now() - at < 60_000 ? undefined : formatAgo(new Date(at).toISOString(), locale)
  const measured = (seconds: number | null | undefined, at: number) => ({
    value: seconds == null ? "–" : duration(seconds),
    note: t("numbers.measured", ago(at)),
  })
  const answered = (
    { status, seconds, url }: { status: number; seconds?: number | null; url: string },
    at: number,
  ): Omit<Figure, "id"> => {
    const { host, pathname } = new URL(url)
    const site = pathname === "/" ? host : host + pathname
    if (isErrorPage(status))
      return {
        label: t("numbers.site"),
        value: t("numbers.status", status),
        note: t("numbers.errorPage", site, ago(at)),
        short: t("numbers.errorPageShort"),
        tone: "fail",
      }
    const home = status === 404 && pathname === "/"
    return {
      label: t("usage.latency"),
      value: seconds == null ? t("numbers.status", status) : duration(seconds),
      note: t("common.clauses", [
        t("numbers.measured", ago(at)),
        t(home ? "numbers.homeAnswered" : "numbers.siteAnswered", site, status),
      ]),
      short: t("numbers.answered", status),
    }
  }
  const notReached = (
    url: string,
    failed?: Schemas.SiteFailure | null,
  ): Omit<Figure, "id" | "label"> => ({
    value: "–",
    tone: "quiet",
    note: t("numbers.notReached"),
    hint: notReachedHint(t, url, failed),
  })
  return { measured, answered, notReached }
}

/** How fast the site answers without request data: from its regular check, else from one request
 * that was just sent. */
function useSiteFigure({ check, site }: Facts): Figure {
  const t = useT()
  const { answered, notReached } = useAnswer()
  const checked = useCheckedFigure(check)
  const base = { id: "responseTime" as const, label: t("usage.latency") }
  if (checked) return { ...base, ...checked }
  if (!site.data) return base
  const { status, seconds, url, failed } = site.data
  // An answer that was here keeps its place when the next request fails.
  if (status == null) return { ...base, ...notReached(url, failed) }
  return { ...base, ...answered({ status, seconds, url }, site.dataUpdatedAt), hint: url }
}

function useCheckedFigure({
  found,
  at,
  history,
}: Facts["check"]): Partial<Omit<Figure, "id">> | undefined {
  const t = useT()
  const { measured, answered, notReached } = useAnswer()
  if (!found) return undefined
  const { url } = found
  const { duration: seconds, up } = found.measured ?? {}
  const chart = <CheckChart data={history.data} />
  // The history knows how often it was down, and why it is.
  if (history.isPending) return { chart }
  if (up !== false) {
    const { value, note } = measured(seconds, at)
    const failures = history.data?.outages.length ?? 0
    const said =
      failures > 0 ? t("numbers.failures", failures, t("usage.rangeLong.24h")) : undefined
    return {
      value,
      note: said ? t("common.clauses", [note, said]) : note,
      short: said,
      hint: url,
      chart,
    }
  }
  const status = downStatus(history.data)
  if (status) return { ...answered({ status, seconds, url }, at), chart }
  return { ...notReached(url), chart }
}

/** The status the site answers its checks with while it is down. */
function downStatus(history?: Schemas.UptimeHistory) {
  const [last] = history ? checkEvents(history) : []
  if (last?.kind !== "down" || last.end) return undefined
  return last.reason?.type === "status" ? last.reason.status : undefined
}

function CheckChart({ data }: { data?: Schemas.UptimeHistory }) {
  return data ? <CheckTrend data={data} /> : <ChartRoom />
}

function CheckTrend({ data }: { data: Schemas.UptimeHistory }) {
  const t = useT()
  const trend = useCheckTrend(data)
  return trend ? (
    <Trend {...trend} look="plain" />
  ) : (
    <p className="flex h-45 items-center justify-center text-sm text-secondary">
      {t("check.noResponse")}
    </p>
  )
}

function useReplicaFigures(service: Service, { rule, site, failing, slots }: Facts) {
  const { t, locale } = useI18n()
  const count = (n: number) =>
    t("numbers.count", new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(n))
  const { ready, desired } = replicaCounts(service)
  const plain = useReadyFigure()
  const each = rule?.waiting != null && ready > 0 ? rule.waiting / ready : undefined
  const figures = {
    waiting: (): Omit<Figure, "id"> => ({
      label: t("numbers.waiting"),
      ...(rule?.waiting == null
        ? { value: "–", tone: "quiet", note: desired === 0 ? t("numbers.notAtZero") : undefined }
        : {
            value: count(rule.waiting),
            note: each ? t("numbers.perReplica", count(Math.max(1, Math.round(each)))) : undefined,
          }),
    }),
    ready: (): Omit<Figure, "id"> => ({
      ...plain(ready, desired),
      ...(rule && slots?.[0] === "waiting" && { note: t("numbers.upTo", count(rule.maximum)) }),
      hint: site.data?.failed ? notReachedHint(t, site.data.url, site.data.failed) : undefined,
      tone: failing && ready < desired ? "fail" : undefined,
    }),
    restarts: (): Omit<Figure, "id"> => ({
      label: t("metric.restarts"),
      value: t("usage.times", new Intl.NumberFormat(locale).format(restartsOf(service))),
      note: t("numbers.sinceStart"),
      tone: failing && restartsOf(service) > 0 ? "fail" : undefined,
    }),
  }
  return (id: "waiting" | "ready" | "restarts"): Figure => ({ id, ...figures[id]() })
}

/** How many replicas of a store are ready. */
export function useReadyFigure() {
  const { t, locale } = useI18n()
  const count = (n: number) => t("numbers.count", new Intl.NumberFormat(locale).format(n))
  return (ready: number, desired: number): Figure => ({
    id: "ready",
    label: t("numbers.ready"),
    value: count(ready),
    note: t("numbers.of", count(desired)),
  })
}

/** How much of a disk is used, or its size while that is not measured. */
export function useStorageFigure() {
  const t = useT()
  const asOf = useAsOf()
  const { memory, amount } = useQuantityFormat()
  const measured = (
    { takenBytes, capacityBytes, replicas, health }: NonNullable<Disk["fill"]>,
    unlimited: boolean | undefined,
    since: number | undefined,
  ): Omit<Figure, "id"> => {
    const whole = memory(capacityBytes)
    const said = since ? asOf(since) : t("numbers.of", whole)
    return {
      label: t("tab.storage"),
      value: memory(takenBytes),
      note: unlimited && !since ? t("numbers.ofServerDisk", whole) : said,
      short: said,
      hint: replicas > 1 ? t("volume.fullestOf", memory(takenBytes), replicas) : undefined,
      tone: health === "fail" ? "fail" : undefined,
    }
  }
  return (disk: Disk | undefined, { state, since }: Fills): Figure => {
    const id = "storage"
    if (state === "unread")
      return {
        id,
        label: t("tab.storage"),
        value: t("numbers.unread"),
        tone: "quiet",
        note: t("numbers.storeFailed"),
      }
    if (disk?.fill) return { id, ...measured(disk.fill, disk.unlimited, since) }
    return {
      id,
      label: t("numbers.diskSize"),
      value: disk?.size ? amount(disk.size, "bytes") : t("disk.room.unknown"),
    }
  }
}

function useRunFigures(project: string, service: Service) {
  const { t, locale } = useI18n()
  const query = useQuery({ ...taskRunsQuery(project, service.name), enabled: !!service.schedule })
  const seconds = useSeconds()
  const kept = useKept(query)
  const read = reading(query)
  const labels = {
    lastRun: t("tasks.last"),
    duration: t("numbers.duration"),
    nextRun: t("tasks.next"),
  }
  const at = (iso: string) => capitalized(formatDayTime(iso, locale))
  const lastRun = (last: Schemas.TaskRun | undefined): Omit<Figure, "id" | "label"> =>
    last
      ? {
          value: t(`tasks.run.${last.status}`),
          note: last.startedAt ? at(last.startedAt) : undefined,
          tone: last.status === "failed" ? "fail" : undefined,
        }
      : { value: t("tasks.noneYet"), tone: "quiet" }
  const duration = (runs: Schemas.TaskRun[]): Omit<Figure, "id" | "label"> => {
    const took = runs[0] && seconds.of(runs[0])
    const usual = usualSeconds(runs)
    return {
      value: took === undefined ? "–" : seconds.words(took),
      tone: took === undefined ? "quiet" : undefined,
      note: usual === undefined ? undefined : t("numbers.usually", seconds.about(usual)),
    }
  }
  const nextRun = (nextAt?: string | null): Omit<Figure, "id" | "label"> => {
    if (service.schedule?.suspended)
      return { value: t("tasks.paused"), tone: "quiet", note: t("tasks.nextPaused") }
    if (!nextAt) return { value: t("tasks.nextUnknown"), tone: "quiet" }
    const left = Date.parse(nextAt) - Date.now()
    return {
      value: at(nextAt),
      note: left > 0 ? t("numbers.left", formatDuration(left, locale, 1)) : undefined,
    }
  }
  return (id: "lastRun" | "duration" | "nextRun"): Figure => {
    const base = { id, label: labels[id] }
    if (!kept.data)
      return read.state === "failed" ? { ...base, value: t("numbers.unread"), tone: "quiet" } : base
    const { runs, nextAt } = kept.data
    if (id === "nextRun") return { ...base, ...nextRun(nextAt) }
    if (id === "duration") return { ...base, ...duration(runs) }
    return {
      ...base,
      ...lastRun(runs[0]),
      chart:
        runs.length > 0 ? <RunBars project={project} service={service} runs={runs} /> : undefined,
    }
  }
}
