// The plan of a change to the cluster's backups, and applying it.
import { useMutation, useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import {
  applyClusterBackups,
  clusterBackupsPlanQuery,
  clusterBackupsQuery,
  refresh,
} from "@/api/queries"
import { ClusterWriteLines, PlanDiffs, PlanFrame, writeAction } from "@/components/cluster-plan"
import { useT } from "@/i18n"
import { writeThing } from "@/model/cluster-backups"
import { AttachFacts, CopyFacts, MoveFacts } from "@/routes/cluster/backup-facts"

type Request = Schemas.BackupsPlanRequest
export type OnPlan = (request: Request, title: string, action?: string) => void
export interface Planning {
  request: Request
  title: string
  action?: string
  applied?: () => void
}

/** The restores, the backups and the projects all change with a write. */
const changed = () => {
  void refresh(clusterBackupsQuery)
}

/** What a change writes, and applying it; planning writes nothing. */
export function PlanDialog({
  request,
  title,
  action,
  applied,
  onPlan,
  onClose,
}: Planning & {
  onPlan: OnPlan
  onClose: () => void
}) {
  const t = useT()
  const plan = useQuery(clusterBackupsPlanQuery(request))
  const apply = useMutation({
    mutationFn: (planned: Schemas.BackupsPlan) =>
      applyClusterBackups({ request, writes: planned.writes }),
    onSuccess: () => {
      changed()
      onClose()
      applied?.()
    },
    onError: changed,
  })
  return (
    <PlanFrame
      title={title}
      plan={plan}
      apply={apply}
      action={action ?? t("plan.apply")}
      ready={(data) => (data?.writes.length ?? 0) > 0}
      onClose={onClose}
    >
      {(data) => (
        <>
          {(data.held?.length ?? 0) > 0 ? null : <Planned writes={data.writes} />}
          {data.copy ? <CopyFacts copy={data.copy} /> : null}
          {request.op === "moveDomains" ? (
            <MoveFacts plan={data} from={request.from} to={request.to} />
          ) : null}
          {request.op === "attachDomains" ? (
            <AttachFacts
              plan={data}
              to={request.to}
              onMove={(from) =>
                onPlan(
                  { op: "moveDomains", from, to: request.to },
                  t("clusterBackups.move.title", request.to),
                  t("clusterBackups.move.action"),
                )
              }
            />
          ) : null}
        </>
      )}
    </PlanFrame>
  )
}

function Planned({ writes }: { writes: Schemas.ClusterWrite[] }) {
  const t = useT()
  return (
    <>
      <ClusterWriteLines
        writes={writes}
        line={(w) => t(`clusterBackups.plan.${writeAction(w)}`, writeThing(t, w))}
      />
      {writes.some((w) => w.target.kind === "Secret") ? (
        <p className="type-meta text-muted-foreground">{t("clusterBackups.plan.keysHidden")}</p>
      ) : null}
      {writes.length > 0 ? <PlanDiffs writes={writes} /> : null}
    </>
  )
}
