import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

/** What a field Zeabur could not use is, in words: where it is, the release, and why. */
export function gapText(t: Translate, gap: Schemas.ViewGap): string {
  const field = gap.object ? `${gap.object} ${gap.path}` : gap.path
  return gap.reason.type === "unset"
    ? t("db.gap.unset", field, gap.version)
    : t("db.gap.unread", field, gap.version, gap.reason.error)
}

/** Whether a list of gaps, absent when the server found none, has one. */
export const hasGaps = (gaps: Schemas.ViewGap[] | undefined): gaps is Schemas.ViewGap[] =>
  (gaps?.length ?? 0) > 0

/** Gaps in one line. */
export const gapsText = (t: Translate, gaps: Schemas.ViewGap[]): string =>
  gaps.map((gap) => gapText(t, gap)).join("; ")
