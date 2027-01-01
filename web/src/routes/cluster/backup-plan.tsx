// The plan of a change to the cluster's backups, and applying it.
import { useMutation, useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { applySetting } from "@/api/queries/settings"
import { clusterBackupsPlanQuery, clusterBackupsQuery } from "@/api/queries/backups"
import { refresh } from "@/api/query-client"
import { ClusterWriteLines, PlanDiffs, PlanFrame, writeAction } from "@/components/cluster-plan"
import { useT } from "@/i18n"
import { writeThing } from "@/model/cluster-backups"
import { AttachFacts, CopyFacts } from "@/routes/cluster/backup-facts"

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
  onClose,
}: Planning & { onClose: () => void }) {
  const t = useT()
  const plan = useQuery(clusterBackupsPlanQuery(request))
  const apply = useMutation({
    mutationFn: (planned: Schemas.BackupsPlan) =>
      applySetting({ type: "backups", request }, planned),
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
          {request.op === "attachDomains" ? (
            <AttachFacts plan={data} project={request.namespace} />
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
