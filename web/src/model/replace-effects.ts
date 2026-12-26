import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

type Rollouts = Schemas.Preview["rollouts"]

export function replaceEffects(t: Translate, rollouts: Rollouts) {
  const interrupted = rollouts.filter((r) => r.downtime)
  const waiting = rollouts.filter((r) => !r.downtime && r.strategy === "OnDelete")
  const rolling = rollouts
    .filter((r) => !r.downtime && r.strategy !== "OnDelete")
    .map((r) => r.workload.name)
  return [
    ...interrupted.map((r) => ({
      title: t("restartAll.interrupts", r.workload.name),
      warn: true,
      hint: t(
        r.strategy === "Recreate"
          ? "restartAll.recreate"
          : r.replicas === 1
            ? "restartAll.one"
            : r.workload.kind === "DaemonSet"
              ? "restartAll.node"
              : "restartAll.gap",
      ),
    })),
    ...(rolling.length
      ? [
          {
            title: t("restartAll.rolling", t("common.list", rolling)),
            hint: t("restartAll.available"),
          },
        ]
      : []),
    ...waiting.map((r) => ({ title: t("preview.roll.onDelete", r.workload.name) })),
  ]
}
