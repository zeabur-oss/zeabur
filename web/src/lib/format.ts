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

export function formatDate(iso: string, locale: string, timeZone = shownZone()): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone }).format(date)
}

const DAY = 86_400_000

/** The day a person would name: "today" and its neighbours by name, any other by its date. */
export function formatDay(iso: string, locale: string, now = Date.now(), timeZone = shownZone()) {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const midnight = (at: Date | number) =>
    Date.parse(new Intl.DateTimeFormat("en-CA", { timeZone }).format(at))
  const days = Math.round((midnight(date) - midnight(now)) / DAY)
  if (Math.abs(days) > 1)
    return new Intl.DateTimeFormat(locale, { month: "numeric", day: "numeric", timeZone }).format(
      date,
    )
  const named = new Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(days, "day")
  return named.charAt(0).toUpperCase() + named.slice(1)
}

/** "Today 03:00": the day as {@link formatDay} says it, with the time. */
export function formatDayTime(
  iso: string,
  locale: string,
  now = Date.now(),
  timeZone = shownZone(),
) {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const time = new Intl.DateTimeFormat(locale, { timeStyle: "short", timeZone }).format(date)
  return `${formatDay(iso, locale, now, timeZone)} ${time}`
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
