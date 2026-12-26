import type { Schemas } from "@/api/client"
import { useI18n, type Translate } from "@/i18n"
import { checkEvents } from "@/model/uptime"
import type { TrendProps } from "@/routes/service/trend-mark"

/** What a failed check got. */
export function reasonWords(t: Translate, reason?: Schemas.OutageReason | null): string {
  if (!reason) return t("check.noAnswer")
  return reason.type === "status" ? t("check.status", reason.status) : t("check.timeout")
}

export const answeredWords = (t: Translate, share: number, locale: string) =>
  t(
    "uptime.answered",
    new Intl.NumberFormat(locale, {
      style: "percent",
      maximumFractionDigits: 2,
      // 99.996% did not always answer.
      roundingMode: "floor",
    }).format(share),
  )

export const millisecondsOf = (seconds: number, locale: string) =>
  new Intl.NumberFormat(locale, {
    style: "unit",
    unit: "millisecond",
    maximumFractionDigits: 0,
  }).format(seconds * 1000)

const secondsOf = (iso: string) => Date.parse(iso) / 1000

/** The response times of a check, with its outages; nothing when it got no response. */
export function useCheckTrend(history: Schemas.UptimeHistory): TrendProps | undefined {
  const { t, locale } = useI18n()
  const times = history.responses.map(({ timestamp }) => secondsOf(timestamp))
  const values = history.responses.map(({ seconds }) => (seconds == null ? null : seconds * 1000))
  const known = values.filter((value) => value !== null)
  const [first = 0, last = first] = [times[0], times.at(-1)]
  const words = (value: number) => millisecondsOf(value / 1000, locale)
  if (known.length === 0) return undefined
  return {
    times,
    lines: [{ id: "response", name: t("uptime.duration"), values, colour: "var(--progress)" }],
    guides: [],
    marks: [],
    spans: checkEvents(history).map(({ kind, start, end }) => ({
      kind,
      from: Math.max(first, start ? secondsOf(start) : first),
      to: end ? Math.min(last, secondsOf(end)) : last,
    })),
    format: words,
    tick: words,
    unit: 10,
    label: t("check.chart", words(known.reduce((sum, value) => sum + value, 0) / known.length)),
  }
}
