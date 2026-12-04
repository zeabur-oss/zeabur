import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

/** What a field Zeabur could not use is, in words: where it is, the `apiVersion` it is of, and why. */
export function gapText(t: Translate, gap: Schemas.ViewGap): string {
  const field = gap.object ? `${gap.object} ${gap.path}` : gap.path
  return gap.reason.type === "unset"
    ? t("db.gap.unset", field, gap.version)
    : t("db.gap.unread", field, gap.version, gap.reason.error)
}
