import { useMutation, useQuery } from "@tanstack/react-query"

import { isStatus } from "@/api/client"
import {
  applyBuildPermissions,
  buildPermissionsPlanQuery,
  clusterGapsQuery,
} from "@/api/queries/gaps"
import { refresh } from "@/api/query-client"
import { PlanDiffs, PlanFrame } from "@/components/cluster-plan"
import { useT } from "@/i18n"

export function BuildPermissionsDialog({ onClose }: { onClose: () => void }) {
  const t = useT()
  const plan = useQuery(buildPermissionsPlanQuery)
  const apply = useMutation({
    mutationFn: applyBuildPermissions,
    onSuccess: () => {
      void refresh(clusterGapsQuery)
      onClose()
    },
    onError: (error) => {
      if (isStatus(error, 409)) void plan.refetch()
    },
  })
  return (
    <PlanFrame
      title={t("gap.allowBuilds")}
      plan={plan}
      apply={apply}
      ready={(data) => !!data?.writes.length && !plan.isError}
      action={t("plan.apply")}
      what={t("gap.allowBuilds")}
      onClose={onClose}
    >
      {({ writes }) =>
        writes.length ? (
          <>
            <p>{t("buildPermissions.lead")}</p>
            <PlanDiffs writes={writes} />
          </>
        ) : (
          <p>{t("buildPermissions.done")}</p>
        )
      }
    </PlanFrame>
  )
}
