import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

/** Downtime means the strategy permits a gap, not that it has happened. */
export function replacementKey({
  workload,
  strategy,
  replicas,
  downtime,
  readinessProbe,
}: Schemas.Rollout) {
  if (replicas === 0) return "restartAll.idle"
  if (strategy === "OnDelete") return "preview.roll.onDelete"
  if (strategy === "Recreate") return "restartAll.recreate"
  if (downtime) {
    if (workload.kind === "DaemonSet") return "restartAll.node"
    return replicas === 1 ? "restartAll.one" : "restartAll.gap"
  }
  if (readinessProbe === false) return "restartAll.noCheck"
  if (readinessProbe && replicas === 1 && workload.kind === "Deployment")
    return "restartAll.checked"
  return "restartAll.rolling"
}

export function replaceEffects(
  t: Translate,
  rollouts: Schemas.Rollout[],
  named = (names: string[], say: (list: string) => string) => say(t("common.list", names)),
) {
  const groups = new Map<ReturnType<typeof replacementKey>, { names: string[]; warn: boolean }>()
  for (const rollout of rollouts) {
    const key = replacementKey(rollout)
    const group = groups.get(key) ?? { names: [], warn: false }
    group.names.push(rollout.workload.name)
    group.warn ||= rollout.downtime
    groups.set(key, group)
  }
  return [...groups]
    .map(([key, { names, warn }]) => ({
      title: named(names, (list) => t(key, list)),
      warn,
    }))
    .sort((a, b) => Number(b.warn) - Number(a.warn))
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

/** Whether data goes that is more than scratch space. */
export const losesDisks = (losses: readonly Schemas.DataLoss[]) =>
  losses.some((loss) => loss.kind !== "emptyDir")
