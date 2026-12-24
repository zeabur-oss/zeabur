// The first thing the page says: one cause, since when, whom it affects, whether anyone is told,
// and one next step.
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { GateTip, type Gate } from "@/components/gate"
import { ListRow } from "@/components/list-row"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import type { Cause } from "@/model/cluster-backup-page"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

export type NextStep =
  | "updateKeys"
  | "checkLocation"
  | "addLocation"
  | "addSchedule"
  | "resume"
  | "backupNow"
  | "openVelero"
  | "details"
  | "openProject"

const STEPS: Partial<Record<Cause["kind"], NextStep>> = {
  serverDown: "openVelero",
  noLocation: "addLocation",
  noSchedule: "addSchedule",
  paused: "resume",
  failed: "details",
  partial: "details",
  data: "openProject",
  waiting: "backupNow",
  ok: "backupNow",
}

/** The one step for a cause. */
function nextStep(cause: Cause): NextStep | undefined {
  if (cause.kind !== "location") return STEPS[cause.kind]
  return cause.location?.problem === "accessDenied" ? "updateKeys" : "checkLocation"
}

function what(t: Translate, cause: Cause): string {
  switch (cause.kind) {
    case "location":
      return t(
        `clusterBackups.cause.${cause.location?.problem ?? "other"}`,
        cause.location?.name ?? "",
      )
    case "data":
      return t("clusterBackups.cause.data", cause.affected)
    default:
      return t(`clusterBackups.cause.${cause.kind}`)
  }
}

/** Failures say since when nothing has been backed up. */
function useTitle(cause: Cause): string {
  const { t, locale } = useI18n()
  const said = what(t, cause)
  const failing = ["location", "failed", "partial"].includes(cause.kind)
  return failing && cause.since
    ? t("clusterBackups.cause.since", said, formatDayTime(cause.since, locale))
    : said
}

function useDetail(cause: Cause, data: Schemas.ClusterBackups): string {
  const { t, locale } = useI18n()
  if (["ok", "waiting", "running"].includes(cause.kind))
    return data.nextRun ? t("clusterBackups.cause.next", formatDayTime(data.nextRun, locale)) : ""
  if (cause.kind === "unknown") return ""
  const { notice } = data
  const told =
    notice.state === "told"
      ? t("clusterBackups.cause.told", t("common.list", notice.channels))
      : t(`clusterBackups.cause.${notice.state === "nobody" ? "nobody" : "toldUnknown"}`)
  return [
    cause.affected > 0 ? t("clusterBackups.cause.affects", cause.affected) : "",
    cause.kind === "data" ? t("common.list", cause.projects) : told,
  ]
    .filter(Boolean)
    .join(t("common.sep"))
}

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
  const step = nextStep(cause)
  const writes = step === "backupNow" || step === "resume"
  const button = step ? (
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
            {button && writes ? <GateTip gate={gate}>{button}</GateTip> : button}
          </ListRow>
        </ul>
      </Card>
      {children}
    </div>
  )
}
