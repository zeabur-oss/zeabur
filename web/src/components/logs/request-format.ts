import { useI18n } from "@/i18n"

/** Seconds as people read them: `38 ms`, `1.2 sec`, `5.2 min`. */
export function useDuration(): (seconds: number) => string {
  const { locale } = useI18n()
  const unit = (name: "minute" | "second" | "millisecond", maximumFractionDigits: number) =>
    new Intl.NumberFormat(locale, { style: "unit", unit: name, maximumFractionDigits })
  const minute = unit("minute", 1)
  const second = unit("second", 1)
  const millisecond = unit("millisecond", 0)
  const fine = unit("millisecond", 1)
  return (seconds) => {
    if (seconds >= 60) return minute.format(seconds / 60)
    if (seconds >= 1) return second.format(seconds)
    return seconds < 0.01 ? fine.format(seconds * 1000) : millisecond.format(seconds * 1000)
  }
}

/** The times of requests, in the zone the interface shows. */
export function useRequestTimes() {
  const { locale, timeZone } = useI18n()
  const time = { hour: "2-digit", minute: "2-digit", hour12: false, timeZone } as const
  const day = { month: "numeric", day: "numeric" } as const
  const formats = {
    clock: new Intl.DateTimeFormat(locale, { ...time, second: "2-digit" }),
    dated: new Intl.DateTimeFormat(locale, { ...time, ...day, second: "2-digit" }),
    minute: new Intl.DateTimeFormat(locale, time),
    datedMinute: new Intl.DateTimeFormat(locale, { ...time, ...day }),
    exact: new Intl.DateTimeFormat(locale, {
      ...time,
      month: "short",
      day: "numeric",
      second: "2-digit",
      fractionalSecondDigits: 3,
    }),
  }
  return (name: keyof typeof formats, iso: string) => formats[name].format(new Date(iso))
}
