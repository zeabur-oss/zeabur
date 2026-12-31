import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { Health } from "@/model/service"

type Coverage = Schemas.BackupCoverage
type Run = Schemas.BackupRun

export const outcomeHealth: Record<Schemas.BackupOutcome, Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
}

/** Whether new data is no longer backed up because the backups themselves do not work. */
export const fails = ({ state }: { state: Schemas.BackupState }) =>
  state === "failing" || state === "stalled"

/** A target's newest kept backup that read and finished, for its time. */
export const finishedOf = (coverage: Coverage): Run | undefined =>
  coverage.points.find((r) => !r.error && r.outcome !== "running")

export type StateBadge =
  | { pill: true; health: Health; label: string; dot: boolean }
  | { pill: false; label: string }

/** How a target's state shows: taken from the server's state only, never from its kept history. */
export function stateBadge(t: Translate, coverage: Coverage): StateBadge {
  const pill = (health: Health, label: string, dot = true): StateBadge => ({
    pill: true,
    health,
    label,
    dot,
  })
  switch (coverage.state) {
    case "ok":
      return pill("ok", t("backups.succeeded"))
    case "failing":
      return finishedOf(coverage)?.outcome === "partiallyFailed"
        ? pill(outcomeHealth.partiallyFailed, t("backups.partiallyFailed"))
        : pill(outcomeHealth.failed, t("backups.failed"))
    case "stalled":
      return pill("warn", t("db.backup.stalled"))
    case "unknown":
      return pill("idle", t("backups.unknown"))
    case "off":
    case "notInstalled":
      return pill("warn", finishedOf(coverage) ? t("backups.off") : t("backups.none"), false)
    case "unscheduled":
      if (coverage.target.kind === "namespace")
        return { pill: false, label: t("backups.unscheduled") }
      return pill(
        "warn",
        finishedOf(coverage) ? t("backups.unscheduled") : t("backups.none"),
        false,
      )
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
