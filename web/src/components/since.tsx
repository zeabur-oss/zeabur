import { useI18n, useT } from "@/i18n"
import { formatAgo, formatDuration, formatTime } from "@/lib/format"
import { sinceOf } from "@/model/recent"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

export function Since({ of }: { of: Parameters<typeof sinceOf>[0] }) {
  const t = useT()
  const { locale } = useI18n()
  const since = sinceOf(of)
  if (!since) return null
  const { as, at } = since
  const ago = formatAgo(at, locale)
  const words = {
    stopped: () => t("overview.lastStopped", ago),
    waiting: () => t("overview.waitingFor", formatDuration(Date.now() - Date.parse(at), locale, 1)),
    started: () => t("overview.started", ago),
  }
  return (
    <Tooltip content={formatTime(at, locale)}>
      <time dateTime={at}>{words[as]()}</time>
    </Tooltip>
  )
}
