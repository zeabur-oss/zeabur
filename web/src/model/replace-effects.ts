import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

type Rollouts = Schemas.Preview["rollouts"]

export function replaceEffects(t: Translate, rollouts: Rollouts): string[] {
  const interrupted = rollouts.filter((r) => r.downtime).map((r) => r.workload.name)
  const waiting = rollouts.filter((r) => !r.downtime && r.strategy === "OnDelete")
  const rolling = rollouts
    .filter((r) => !r.downtime && r.strategy !== "OnDelete")
    .map((r) => r.workload.name)
  return [
    ...(interrupted.length > 0 ? [t("restartAll.interrupts", t("common.list", interrupted))] : []),
    ...(rolling.length ? [t("restartAll.rolling", t("common.list", rolling))] : []),
    ...waiting.map((r) => t("preview.roll.onDelete", r.workload.name)),
  ]
}
