import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

/** What replacing the replicas does: who the server says may stop for a short time, and who does
 * not. */
export function replaceEffects(t: Translate, rollouts: Schemas.Preview["rollouts"]): string[] {
  const interrupted = rollouts.filter((r) => r.downtime).map((r) => r.workload.name)
  const waiting = rollouts.filter((r) => !r.downtime && r.strategy === "OnDelete")
  const rolling = rollouts.length - interrupted.length - waiting.length
  return [
    ...(interrupted.length > 0 ? [t("restartAll.interrupts", t("common.list", interrupted))] : []),
    ...(rolling > 0
      ? [t(interrupted.length > 0 ? "restartAll.others" : "restartAll.rolling")]
      : []),
    ...waiting.map((r) => t("preview.roll.onDelete", r.workload.name)),
  ]
}
