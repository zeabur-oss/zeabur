// The first thing the page says: one cause, since when, whom it affects, whether anyone is told,
// and one next step.
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import type { Gate } from "@/components/gate"
import { ListRow } from "@/components/list-row"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { isRefused } from "@/lib/status"
import { nextStep, type Cause, type NextStep } from "@/model/cluster-backup-page"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

function what(t: Translate, cause: Cause): string {
  switch (cause.kind) {
    case "location":
      return t(
        `clusterBackups.cause.${cause.location?.problem ?? "other"}`,
        cause.location?.name ?? "",
      )
    case "data":
      return t("clusterBackups.cause.data", cause.affected)
    case "timesUnknown":
      return t("clusterBackups.cause.timesUnknown", cause.schedule ?? "")
    case "unread":
      return t(cause.otherKey ? "clusterBackups.cause.otherKey" : "clusterBackups.cause.unread")
    default:
      return t(`clusterBackups.cause.${cause.kind}`)
  }
}

/** Failures say since when nothing has been backed up. */
function useTitle(cause: Cause): string {
  const { t, locale } = useI18n()
  const said = what(t, cause)
  const failing = ["location", "failed", "partial", "missed"].includes(cause.kind)
  return failing && cause.since
    ? t("clusterBackups.cause.since", said, formatDayTime(cause.since, locale))
    : said
}

/** Whether anyone hears of it. The alert is about a backup that failed, not one that never ran. */
function told(t: Translate, cause: Cause, notice: Schemas.ClusterBackups["notice"]): string {
  if (cause.kind === "missed" || cause.kind === "scheduleRefused") return ""
  if (notice.state === "told")
    return t("clusterBackups.cause.told", t("common.list", notice.channels))
  return notice.state === "nobody" ? t("clusterBackups.cause.nobody") : ""
}

const unreadReason = (error: Schemas.Status | null | undefined) =>
  error && !isRefused(error) ? error.message : ""

function useDetail(cause: Cause, data: Schemas.ClusterBackups): string {
  const { t, locale } = useI18n()
  const next = data.nextRun
    ? t("clusterBackups.cause.next", formatDayTime(data.nextRun, locale))
    : ""
  if (["ok", "waiting", "running"].includes(cause.kind)) return next
  if (cause.kind === "unread")
    return t("common.sentences", [
      cause.otherKey ? t("clusterBackups.cause.otherKeyFix") : undefined,
      next,
    ])
  if (["unknown", "timesUnknown"].includes(cause.kind)) return unreadReason(data.verdict.error)
  const affected =
    cause.affected === 0
      ? undefined
      : cause.kind === "data" && cause.projects.length > 0
        ? t(
            "clusterBackups.cause.affectsProjects",
            cause.affected,
            t("common.list", cause.projects),
          )
        : t("clusterBackups.cause.affects", cause.affected)
  return t("common.sentences", [
    affected,
    cause.kind === "data" ? undefined : told(t, cause, data.notice),
    // Kubernetes' own words, which end as they are.
    data.verdict.reason ?? undefined,
  ])
}

/** The steps that change nothing. */
const READS: ReadonlySet<NextStep> = new Set(["openVelero", "details", "openProject"])

export function CauseCard({
  cause,
  data,
  gate,
  onStep,
  children,
}: {
  cause: Cause
  data: Schemas.ClusterBackups
  gate: Gate
  onStep: (step: NextStep) => void
  /** What could not be read. */
  children?: ReactNode
}) {
  const t = useT()
  const title = useTitle(cause)
  const detail = useDetail(cause, data)
  const step = nextStep(data, cause)
  const button =
    step && (gate.open || READS.has(step)) ? (
      <Button
        size="sm"
        variant={cause.tone === "ok" || cause.tone === "progress" ? "secondary" : "default"}
        onClick={() => onStep(step)}
      >
        {t(`clusterBackups.step.${step}`)}
      </Button>
    ) : null
  return (
    <div className="flex flex-col gap-2">
      <Card variant="list" role="status">
        <ul>
          <ListRow tone={cause.tone} title={title} sub={detail || undefined}>
            {button}
          </ListRow>
        </ul>
      </Card>
      {children}
    </div>
  )
}
