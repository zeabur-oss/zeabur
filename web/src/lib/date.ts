import { useI18n } from "@/i18n"

/** A `YYYY-MM-DD` date in the person's locale. */
export function useDate() {
  const { locale } = useI18n()
  return (date: string) =>
    new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone: "UTC" }).format(
      new Date(`${date}T00:00:00Z`),
    )
}
