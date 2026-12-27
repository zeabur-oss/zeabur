// Memory and CPU of a service or a store: what its replicas use together, and that over time.
import { useQuery } from "@tanstack/react-query"

import { historyQuery, usageQuery } from "@/api/queries"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { unreadError } from "@/lib/status"
import type { Pod } from "@/model/service"
import {
  hasValues,
  historyState,
  measured,
  nearLimit,
  seriesOf,
  sumUsage,
  total,
  usageState,
  type Amount,
  type Range,
} from "@/model/usage"
import { ChartRoom, type Figure } from "@/routes/service/numbers"
import { Trend } from "@/routes/service/trend"
import type { TrendMoment } from "@/routes/service/trend-mark"
import { useKept } from "@/routes/service/use-kept"

type Metric = "memory" | "cpu"

/** The time of a value that could not be read again. */
export function useAsOf() {
  const { t, locale, timeZone } = useI18n()
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
    timeZone,
  })
  return (since: number) => t("numbers.asOf", clock.format(since))
}

/** How amounts of CPU or memory are written, and the step their axis is rounded to. */
export function useMetricFormat(metric: Metric) {
  const f = useQuantityFormat()
  return metric === "cpu"
    ? { value: f.cpu, tick: f.coresExact, unit: 1 }
    : { value: f.memory, tick: f.memory, unit: 2 ** 20 }
}

/** What metrics-server measures of `pods`. */
export function useAmounts(project: string, pods: Pod[], enabled = true) {
  const query = useQuery({ ...usageQuery(project), enabled })
  const kept = useKept(query, ({ pods: list }) => !unreadError(list))
  const last = usageState(query)
  const absent = last === "not-installed" || last === "refused"
  return {
    /** `none`: nothing measures it, or the person may not read it. */
    state: absent
      ? ("none" as const)
      : (last ?? kept.data)
        ? ("known" as const)
        : ("loading" as const),
    sum: kept.data && sumUsage(measured({ pods }, kept.data)),
    since: kept.since,
  }
}

export type Amounts = ReturnType<typeof useAmounts>

const limitOf = (metric: Metric, replicas: number, limits?: Amount) => {
  const each = limits?.[metric]
  return each === undefined ? undefined : each * replicas
}

/** One of them in words: the use, and what it is limited to. */
export function useAmountWords() {
  const t = useT()
  const asOf = useAsOf()
  const formats = { memory: useMetricFormat("memory"), cpu: useMetricFormat("cpu") }
  const most = (limit: number | undefined, format: (value: number) => string) =>
    limit === undefined ? t("usage.noMax") : t("usage.maxWord", format(limit))
  return (
    metric: Metric,
    { sum, since }: Amounts,
    pods: Pod[],
    /** What one replica is limited to; absent where that is not known. */
    limits?: Amount,
  ): Pick<Figure, "value" | "note" | "tone"> => {
    const { value } = formats[metric]
    if (pods.length === 0) return { value: "–", tone: "quiet", note: t("numbers.notAtZero") }
    if (!sum) return { value: t("numbers.unread"), tone: "quiet", note: t("numbers.usageFailed") }
    const used = sum[metric]
    if (used === undefined) return { value: "–", tone: "quiet", note: t("usage.noSampleShort") }
    const limit = limitOf(metric, sum.pods, limits)
    return {
      value: (
        <>
          {metric === "memory" && nearLimit(used, limit) ? (
            <StatusDot health="warn" className="mr-1.5 align-middle" />
          ) : null}
          {value(used)}
        </>
      ),
      note: since ? asOf(since) : limits && most(limit, value),
    }
  }
}

interface Past {
  project: string
  workload: { kind: string; name: string }
  range: Range
}

/** Whether the metrics store has memory and CPU of `workload` over time. */
export function useHasPast({ project, workload, range }: Past, enabled: boolean): boolean {
  const { data, isError } = useQuery({
    ...historyQuery(project, workload.kind, workload.name, range),
    enabled,
  })
  return data !== undefined && historyState(data, isError) === "installed"
}

export function AmountChart({
  project,
  workload,
  range,
  metric,
  moments,
}: Past & { metric: Metric; moments?: TrendMoment[] }) {
  const t = useT()
  const { value, tick, unit } = useMetricFormat(metric)
  const { data, isError } = useQuery(historyQuery(project, workload.kind, workload.name, range))
  if (!data && !isError) return <ChartRoom />
  const all = data && seriesOf(data)
  const series = all?.[metric] ?? []
  const long = t(`usage.rangeLong.${range}`)
  if (!all || !hasValues(series))
    return (
      <p className="flex h-45 items-center justify-center text-sm text-secondary">
        {t("recent.noSamples", long)}
      </p>
    )
  return (
    <Trend
      look="plain"
      times={all.times}
      lines={[
        {
          id: metric,
          name: t(`resources.${metric}`),
          values: total(series).values,
          colour: "var(--progress)",
        },
      ]}
      guides={[]}
      marks={[]}
      moments={moments}
      format={value}
      tick={tick}
      topTick={value}
      unit={unit}
      label={t("usage.chartLabel", t(`resources.${metric}`), long)}
    />
  )
}
