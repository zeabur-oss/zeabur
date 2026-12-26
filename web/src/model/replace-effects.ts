import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

type Rollouts = Schemas.Preview["rollouts"]

const REASONS = ["recreate", "one", "node", "gap"] as const

/** Why the service may stop for a moment. */
function reasonOf({ strategy, replicas, workload }: Rollouts[number]): (typeof REASONS)[number] {
  if (strategy === "Recreate") return "recreate"
  if (replicas === 1) return "one"
  return workload.kind === "DaemonSet" ? "node" : "gap"
}

export function replaceEffects(t: Translate, rollouts: Rollouts) {
  const names = (some: Rollouts) =>
    t(
      "common.list",
      some.map((r) => r.workload.name),
    )
  const interrupted = REASONS.map((reason) => ({
    reason,
    some: rollouts.filter((r) => r.downtime && reasonOf(r) === reason),
  })).filter(({ some }) => some.length > 0)
  const waiting = rollouts.filter((r) => !r.downtime && r.strategy === "OnDelete")
  const rolling = rollouts.filter((r) => !r.downtime && r.strategy !== "OnDelete")
  return [
    ...interrupted.map(({ reason, some }) => ({
      title: t("restartAll.interrupts", names(some)),
      warn: true,
      hint: t(`restartAll.${reason}`),
    })),
    ...(rolling.length
      ? [{ title: t("restartAll.rolling", names(rolling)), hint: t("restartAll.available") }]
      : []),
    ...waiting.map((r) => ({ title: t("preview.roll.onDelete", r.workload.name) })),
  ]
}

/** One row for the scratch space that new replicas start without. It isn't lost data. */
export function scratchRows(t: Translate, losses: Schemas.DataLoss[]) {
  const emptied = losses.filter((loss) => loss.kind === "emptyDir")
  if (!emptied.length) return []
  const names = new Set(emptied.map((loss) => loss.workload?.name ?? ""))
  const paths = new Set(emptied.flatMap((loss) => loss.mountPaths ?? []))
  return [
    {
      title: t("restartAll.scratch", t("common.list", [...names])),
      hint: paths.size ? t("restartAll.scratchPaths", [...paths].join(t("common.sep"))) : undefined,
    },
  ]
}
