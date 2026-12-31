// The requests to a service over time, as Usage and Overview draw them.
import { useI18n, useT } from "@/i18n"
import { requestSeries, type ServiceRequests } from "@/model/requests"
import { useDuration } from "@/components/logs/request-format"
import type { TrendProps } from "@/components/numbers/trend-mark"

export function useRequestFormat() {
  const { locale } = useI18n()
  const t = useT()
  const one = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 })
  const share = new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 1 })
  return {
    number: (n: number) => one.format(n),
    average: (n: number) => one.format(n < 10 ? n : Math.round(n)),
    times: (n: number) => t("usage.times", one.format(n)),
    /** A share that is not zero never reads as zero. */
    share: (n: number) => (n > 0 && n < 0.001 ? `<${share.format(0.001)}` : share.format(n)),
    duration: useDuration(),
  }
}

/** The three charts of the requests, without the marks and links of a page. */
export function useRequestTrends(data: ServiceRequests) {
  const t = useT()
  const f = useRequestFormat()
  const series = requestSeries(data)
  const long = t(`usage.rangeLong.${data.range}`)
  const requests: TrendProps = {
    times: series.times,
    lines: [
      {
        id: "requests",
        name: t("usage.requestsLine"),
        values: series.perMinute,
        colour: "var(--progress)",
      },
    ],
    guides: [],
    marks: [],
    format: f.number,
    tick: f.number,
    // Half of an axis rounded to fours is a whole number.
    unit: 4,
    label: t("usage.chartLabel", t("usage.requests"), long),
  }
  const errorRate: TrendProps = {
    times: series.times,
    lines: [
      { id: "errors", name: t("usage.errorLine"), values: series.failed, colour: "var(--fail)" },
    ],
    guides: [],
    marks: [],
    format: f.share,
    tick: f.share,
    unit: 0.01,
    most: 1,
    label: t("usage.chartLabel", t("usage.errorRate"), long),
  }
  const latency: TrendProps = {
    times: series.times,
    lines: [
      { id: "p95", name: t("usage.p95"), values: series.p95, colour: "var(--chart-1)" },
      { id: "p50", name: t("usage.p50"), values: series.p50, colour: "var(--chart-2)" },
    ],
    guides: [],
    marks: [],
    format: f.duration,
    tick: f.duration,
    unit: 0.002,
    label: t("usage.chartLabel", t("usage.latency"), long),
  }
  return { series, requests, errorRate, latency }
}
