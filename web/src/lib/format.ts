import type { Translate } from "@/i18n"
import { shownZone } from "@/lib/stores"

/** The date and time in the time zone the person chose, or `timeZone`, with the zone's name, so it
 * can be read beside a schedule written in UTC. */
export function formatTime(iso: string, locale: string, timeZone = shownZone()): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  return new Intl.DateTimeFormat(locale, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
    timeZoneName: "short",
    timeZone,
  }).format(date)
}

const DAY_MS = 86_400_000

/** The calendar day of `date` in `timeZone`, as a count of days. */
function dayNumber(date: Date, timeZone: string | undefined): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    year: "numeric",
    month: "numeric",
    day: "numeric",
    timeZone,
  }).formatToParts(date)
  const part = (type: "year" | "month" | "day") => Number(parts.find((p) => p.type === type)?.value)
  return Date.UTC(part("year"), part("month") - 1, part("day")) / DAY_MS
}

/** "today 02:00", "昨天 02:00", "12 月 20 日 02:00": a day as people say it, for a time near now. */
export function formatDayTime(
  iso: string,
  locale: string,
  now = Date.now(),
  timeZone = shownZone(),
): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const time = new Intl.DateTimeFormat("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    timeZone,
  }).format(date)
  const days = dayNumber(date, timeZone) - dayNumber(new Date(now), timeZone)
  // "前天" has a word, "2 days ago" does not.
  const near = new Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(days, "day")
  if (!/\d/.test(near)) return `${near} ${time}`
  const day = new Intl.DateTimeFormat(locale, {
    month: "short",
    day: "numeric",
    year: Math.abs(days) > 180 ? "numeric" : undefined,
    timeZone,
  }).format(date)
  const spaced = day.replace(/(\d)(?=[年月日])/g, "$1 ").replace(/([年月])(?=\d)/g, "$1 ")
  return `${spaced} ${time}`
}

export function formatAgo(iso: string, locale: string, now = Date.now()): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const seconds = Math.round((date.getTime() - now) / 1000)
  const format = new Intl.RelativeTimeFormat(locale, { numeric: "auto" })
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["day", 86_400],
    ["hour", 3_600],
    ["minute", 60],
  ]
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return format.format(Math.round(seconds / size), unit)
  }
  return format.format(seconds, "second")
}

/** "today 09:12", "昨天 16:20", "5 天前": a time in a list of what happened lately. */
export function formatMoment(
  iso: string,
  locale: string,
  now = Date.now(),
  timeZone = shownZone(),
): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const days = dayNumber(new Date(now), timeZone) - dayNumber(date, timeZone)
  return days <= 1 ? formatDayTime(iso, locale, now, timeZone) : formatAgo(iso, locale, now)
}

/** "4 minutes", "1 小時 5 分鐘": how long something lasted, in its `most` largest units. */
export function formatDuration(ms: number, locale: string, most = 2): string {
  const minutes = Math.max(1, Math.round(ms / 60_000))
  const units = [
    ["day", Math.floor(minutes / 1440)],
    ["hour", Math.floor(minutes / 60) % 24],
    ["minute", minutes % 60],
  ] as const
  const first = units.findIndex(([, count]) => count > 0)
  return units
    .slice(first, first + most)
    .filter(([, count]) => count > 0)
    .map(([unit, count]) =>
      new Intl.NumberFormat(locale, { style: "unit", unit, unitDisplay: "long" })
        .format(count)
        .replace(/(\d)(?=\p{Script=Han})/gu, "$1 "),
    )
    .join(" ")
}

/** A Go duration ("36h0m0s") as [`formatDuration`] writes it; one that doesn't read stays as it is. */
export function formatGoDuration(duration: string, locale: string): string {
  const parts = /^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?$/.exec(duration)
  if (!duration || !parts) return duration
  const [hours = 0, minutes = 0, seconds = 0] = parts.slice(1).map((part) => Number(part ?? 0))
  return formatDuration(((hours * 60 + minutes) * 60 + seconds) * 1000, locale, 3)
}

export function formatDate(iso: string, locale: string, timeZone = shownZone()): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone }).format(date)
}

/** The day a person would name: "today" and its neighbours by name, any other by its date. */
export function formatDay(iso: string, locale: string, now = Date.now(), timeZone = shownZone()) {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const days = dayNumber(date, timeZone) - dayNumber(new Date(now), timeZone)
  if (Math.abs(days) > 1)
    return new Intl.DateTimeFormat(locale, { month: "numeric", day: "numeric", timeZone }).format(
      date,
    )
  return capitalized(new Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(days, "day"))
}

/** "Updated just now", "Updated 3m ago": how long ago the page last heard from the cluster. */
export function updatedWords(t: Translate, updatedAt: number, now: number): string {
  const seconds = Math.max(0, Math.floor((now - updatedAt) / 1000))
  if (seconds < 60) return t("freshness.justNow")
  if (seconds < 3_600) return t("freshness.ago", Math.floor(seconds / 60), "minute")
  if (seconds < 86_400) return t("freshness.ago", Math.floor(seconds / 3_600), "hour")
  return t("freshness.ago", Math.floor(seconds / 86_400), "day")
}

const SIZE_UNITS = ["B", "kB", "MB", "GB", "TB"]

/** Decimal units, one decimal from kB up: `12.4 MB`. */
export function formatSize(bytes: number, locale: string): string {
  let value = bytes
  let unit = 0
  while (value >= 1000 && unit < SIZE_UNITS.length - 1) {
    value /= 1000
    unit += 1
  }
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: unit === 0 ? 0 : 1 })
  return `${number.format(value)} ${SIZE_UNITS[unit]}`
}

/** A phrase as the start of a line: "today 02:00" as "Today 02:00". */
export const capitalized = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)
