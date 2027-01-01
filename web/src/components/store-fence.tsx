// The plan that lets only a store's own components and Zeabur reach it, from the cluster
// suggestion `store-open`.
import { useMutation, useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { applySetting } from "@/api/queries/settings"
import { clusterGapsQuery, storeFencePlanQuery } from "@/api/queries/gaps"
import { refresh } from "@/api/query-client"
import { PlanDiffs, PlanFrame } from "@/components/cluster-plan"
import { useT } from "@/i18n"

export function StoreFenceDialog({ name, onClose }: { name: string; onClose: () => void }) {
  const t = useT()
  const plan = useQuery(storeFencePlanQuery(name))
  const apply = useMutation({
    mutationFn: (planned: Schemas.StoreFencePlan) =>
      applySetting({ type: "storeFence", name }, planned),
    onSuccess: () => {
      void refresh(clusterGapsQuery)
      onClose()
    },
  })
  return (
    <PlanFrame
      title={t("storeFence.title")}
      plan={plan}
      apply={apply}
      action={t("plan.apply")}
      what={t("storeFence.what")}
      onClose={onClose}
    >
      {(data) => (
        <>
          <p>{t("storeFence.lead")}</p>
          <PlanDiffs writes={data.writes} />
        </>
      )}
    </PlanFrame>
  )
}
