import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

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
