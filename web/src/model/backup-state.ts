import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { Health } from "@/model/service"

type Coverage = Schemas.BackupCoverage
type Run = Schemas.BackupRun

/** A target's newest kept backup that read and finished, for its time. */
export const finishedOf = (coverage: Coverage): Run | undefined =>
  coverage.points.find((r) => !r.error && r.outcome !== "running")

export type StateBadge =
  | { pill: true; health: Health; label: string; dot: boolean }
  | { pill: false; label: string }

/** How a target's state shows: taken from the server's state only, never from its kept history. */
export function stateBadge(t: Translate, coverage: Coverage): StateBadge {
  const pill = (label: string, dot = true): StateBadge => ({
    pill: true,
    health: coverage.health,
    label,
    dot,
  })
  switch (coverage.state) {
    case "ok":
      return pill(t("backups.succeeded"))
    case "failing":
    case "stalled":
      return pill(
        finishedOf(coverage)?.outcome === "partiallyFailed"
          ? t("backups.partiallyFailed")
          : t("backups.failed"),
      )
    case "unknown":
      return pill(t("backups.unknown"))
    case "unscheduled":
    case "off":
    case "notInstalled":
      if (coverage.target.kind === "namespace")
        return { pill: false, label: t("backups.unscheduled") }
      return pill(finishedOf(coverage) ? t("backups.unscheduled") : t("backups.none"), false)
    case "waiting":
      return {
        pill: false,
        label:
          coverage.points.find((r) => !r.error)?.outcome === "running"
            ? t("backups.running")
            : t("backups.noRun"),
      }
  }
}
