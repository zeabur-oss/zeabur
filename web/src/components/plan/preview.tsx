import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { engineName } from "@/model/databases"
import type { Health } from "@/model/service"

type Preview = Schemas.Preview
type Rollout = Schemas.Rollout

const starts = (rollout: Rollout) => rollout.actions.every((a) => a === "start")
const stops = (rollout: Rollout) => rollout.actions.every((a) => a === "stop")

function rolloutText(t: Translate, rollout: Rollout): string {
  const name = rollout.workload.name
  const parts = rollout.actions.map((action) => {
    switch (action) {
      case "roll":
        return rollout.strategy === "Recreate"
          ? t("preview.roll.recreate", name)
          : rollout.strategy === "OnDelete"
            ? t("preview.roll.onDelete", name)
            : t("preview.roll.rolling", name)
      case "scale":
        return t("preview.scale", name, rollout.fromReplicas ?? 0, rollout.replicas ?? 0)
      case "start":
        return t("preview.start", name, rollout.replicas ?? 1)
      case "stop":
        return t("preview.stop", name)
      case "pendingRestart":
        return t("preview.pendingRestart", name)
    }
  })
  return t("common.sentences", parts)
}

/** What each kind of loss says; `disk` is the claim or the volume, `some` when replicas stay. */
const LOSSES: Record<
  Schemas.DataLoss["kind"],
  (t: Translate, name: string, disk: string, paths: string, some: boolean) => string
> = {
  claimDeleted: (t, _, disk, paths) => t("preview.loss.claimDeleted", disk, paths),
  emptyDir: (t, name, disk, paths) => t("preview.loss.emptyDir", name, disk, paths),
  container: (t, name, _, paths) => t("preview.loss.container", name, paths),
  claimsOfStatefulSet: (t, name, _, __, some) =>
    t(some ? "preview.loss.removedReplicas" : "preview.loss.statefulSet", name),
}

export const lossText = (t: Translate, loss: Schemas.DataLoss, rollouts: Rollout[]) =>
  LOSSES[loss.kind](
    t,
    loss.workload?.name ?? "",
    loss.claim ?? loss.volume ?? "",
    (loss.mountPaths ?? []).join(t("common.sep")),
    rollouts.some(
      ({ workload, actions, replicas }) =>
        workload.kind === loss.workload?.kind &&
        workload.name === loss.workload.name &&
        actions.includes("scale") &&
        !!replicas,
    ),
  )

function Line({ health, children }: { health: Health; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2 text-sm">
      <StatusDot health={health} className="mt-1.5" />
      <span className="min-w-0">{children}</span>
    </li>
  )
}

/** Whether the plan loses data that is more than scratch space. */
export const losesData = ({ preview }: Schemas.PlanResponse) =>
  preview?.dataLoss.some((loss) => loss.kind !== "emptyDir") ?? false

/** The data the plan loses. */
export function DataLosses({
  preview,
  warnedClaims = [],
  scratch = true,
}: {
  preview?: Preview | null
  /** Deleted claims a plan warning already describes, with the volume's reclaim policy. */
  warnedClaims?: string[]
  /** False where a row says which scratch space is emptied. */
  scratch?: boolean
}) {
  const t = useT()
  const losses = (preview?.dataLoss ?? []).filter(
    (loss) =>
      (scratch || loss.kind !== "emptyDir") &&
      !(loss.kind === "claimDeleted" && loss.claim && warnedClaims.includes(loss.claim)),
  )
  if (losses.length === 0) return null
  const lines = new Set(losses.map((loss) => lossText(t, loss, preview?.rollouts ?? [])))
  return (
    <ul className="flex flex-col gap-1.5" aria-label={t("preview.dataLoss")}>
      {[...lines].map((line) => (
        <Line key={line} health="fail">
          {line}
        </Line>
      ))}
    </ul>
  )
}

/** What the plan does to running pods beyond what its sentences or rows already say. */
export function PlanPreview({
  preview,
  warnedClaims,
  said = [],
  rollouts: showRollouts = true,
  removals: showRemovals = true,
  saidIn = [],
}: {
  preview: Preview
  /** See {@link DataLosses}. */
  warnedClaims?: string[]
  /** Workloads the sentences already speak of; their rollout is not said again. */
  said?: readonly Schemas.WorkloadRef[]
  /** False where a table already says what happens to each service. */
  rollouts?: boolean
  /** False where the sentences or rows already say what is removed. */
  removals?: boolean
  /** The plan's sentences; a domain they name is not said again. */
  saidIn?: readonly string[]
}) {
  const t = useT()
  const isSaid = (r: Rollout) =>
    said.some((w) => w.kind === r.workload.kind && w.name === r.workload.name)
  const rollouts = showRollouts
    ? preview.rollouts
        .filter((r) => !isSaid(r))
        .toSorted((a, b) => Number(b.downtime) - Number(a.downtime))
    : []
  const named = new Set(saidIn.flatMap((line) => line.split(/[^\w.*-]+|\.(?=\s|$)/)))
  const startsToo: (readonly [string, string])[] = showRollouts
    ? [
        ...preview.databases.map(
          (d) =>
            [
              `db/${d.name}`,
              t("preview.database", d.name, engineName(d.engine), d.instances),
            ] as const,
        ),
        ...preview.domains
          .filter((host) => !named.has(host))
          .map((host) => [`domain/${host}`, t("preview.domain", host)] as const),
      ]
    : []
  const removals = showRemovals ? preview.removals : []
  return (
    <div className="flex flex-col gap-3 empty:hidden">
      {(
        [
          ["preview.starts", rollouts.filter(starts), startsToo],
          ["preview.restarts", rollouts.filter((r) => !starts(r) && !stops(r)), []],
          ["preview.stops", rollouts.filter(stops), []],
        ] as const
      ).map(([heading, list, more]) =>
        list.length + more.length > 0 ? (
          <section key={heading} aria-label={t(heading)} className="flex flex-col gap-1.5">
            <h3 className="type-meta font-medium text-muted-foreground">{t(heading)}</h3>
            <ul className="flex flex-col gap-1.5">
              {list.map((rollout) => (
                <Line
                  key={`${rollout.workload.kind}/${rollout.workload.name}`}
                  health={rollout.downtime ? "warn" : "idle"}
                >
                  {rolloutText(t, rollout)}
                  {rollout.downtime && !stops(rollout) ? (
                    <span className="text-warn-strong">
                      {t("common.gap")}
                      {t(
                        rollout.strategy === "Recreate" ? "preview.downtime" : "preview.interrupts",
                      )}
                    </span>
                  ) : null}
                </Line>
              ))}
              {more.map(([key, text]) => (
                <Line key={key} health="idle">
                  {text}
                </Line>
              ))}
            </ul>
          </section>
        ) : null,
      )}
      <DataLosses preview={preview} warnedClaims={warnedClaims} />
      {removals.length > 0 ? (
        <ul className="flex flex-col gap-1.5" aria-label={t("preview.removals")}>
          {removals.map((r) => (
            <Line key={`${r.target.kind}/${r.target.name}/${r.path}`} health="warn">
              {t("preview.removal", r.path, r.target.name)}{" "}
              <span className="font-mono text-xs text-muted-foreground" translate="no">
                {r.before}
              </span>
              {r.leftOutOfEdit ? (
                <span className="text-muted-foreground"> {t("preview.leftOut")}</span>
              ) : null}
            </Line>
          ))}
        </ul>
      ) : null}
    </div>
  )
}
