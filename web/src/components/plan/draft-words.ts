import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { projectPlanQuery } from "@/api/queries"
import type { Draft } from "@/components/plan/draft"
import { useT, type Translate } from "@/i18n"
import { partOrder } from "@/model/draft"
import { variableEdits } from "@/model/env-edit"
import type { Service } from "@/model/service"

/** What the draft changes: its variables by name, or how many edits and on which tabs. */
export function describeDraft(
  t: Translate,
  draft: Pick<Draft, "parts" | "count" | "withHeld">,
  service: Pick<Service, "containers">,
): { label: string; detail?: string } {
  const edits = variableEdits(draft.withHeld(), service)
  const list = (names: string[]) => t("common.list", names)
  const variables =
    edits && t("draft.variables", list(edits.removed), list(edits.added), list(edits.changed))
  if (variables && draft.count === 1) return { label: variables }
  const tabs = list(partOrder.filter((p) => draft.parts.includes(p)).map((p) => t(`part.${p}`)))
  return { label: t("draft.count", draft.count), detail: variables ?? tabs }
}

const rolled = new Set<Service["kind"]>(["Deployment", "StatefulSet", "DaemonSet"])

/** What applying changed variables does to the running service, as the server says of a restart:
 * both replace the replicas in the same way. */
export function useDraftEffect(project: string, service: Service, draft: Draft) {
  const t = useT()
  const workload: Schemas.WorkloadRef = { kind: service.kind, name: service.name }
  const changed = draft.withHeld().some((change) => change.op === "env")
  const plan = useQuery({
    ...projectPlanQuery(project, { changes: [{ op: "restart", workload }] }),
    enabled: changed && rolled.has(service.kind),
  })
  if (!changed) return undefined
  if (service.kind === "CronJob") return t("draft.nextRun")
  const rollout = plan.data?.preview.rollouts.find(
    (r) => r.workload.kind === workload.kind && r.workload.name === workload.name,
  )
  if (!rollout || rollout.strategy === "OnDelete") return undefined
  return t(rollout.downtime ? "draft.interrupts" : "draft.rolls")
}
