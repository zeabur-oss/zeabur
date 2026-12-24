import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { projectPlanQuery } from "@/api/queries"
import type { Draft } from "@/components/plan/draft"
import { useT, type Translate } from "@/i18n"
import { partOrder } from "@/model/draft"
import { variableEdits } from "@/model/env-edit"
import type { Service } from "@/model/service"

/** What the draft changes: its variables by name, its settings as `before → after`, and the tab of
 * every other edit. */
export function describeDraft(
  t: Translate,
  draft: Pick<Draft, "unsaid" | "said" | "count" | "withHeld">,
  service: Pick<Service, "containers">,
): { label: string; detail?: string } {
  const edits = variableEdits(draft.withHeld(), service)
  const list = (names: string[]) => t("common.list", names)
  const variables =
    edits && t("draft.variables", list(edits.removed), list(edits.added), list(edits.changed))
  const tabs = partOrder
    .filter((p) => draft.unsaid.includes(p) && !(variables && p === "variables"))
    .map((p) => t(`part.${p}`))
  const items = [...(variables ? [variables] : []), ...draft.said]
  if (draft.count === 1 && items[0]) return { label: items[0] }
  return { label: t("draft.count", draft.count), detail: list([...items, ...tabs]) }
}

type Op = Schemas.Change["op"]

/** These write the pod template, so the running replicas are replaced. */
const replaces = new Set<Op>(["env", "image", "resources", "probe", "securityProfile"])
/** These leave the running replicas alone. */
const quiet = new Set<Op>(["setServiceDisplayName", "configReload", "scale"])

const rolled = new Set<Service["kind"]>(["Deployment", "StatefulSet", "DaemonSet"])

/** What applying does to the running service. Edits that replace its replicas do it as a restart
 * does, and the server says how; of other edits only the review can tell. */
export function useDraftEffect(project: string, service: Service, draft: Draft) {
  const t = useT()
  const workload: Schemas.WorkloadRef = { kind: service.kind, name: service.name }
  const changes = draft.withHeld()
  const changed = changes.some((change) => replaces.has(change.op))
  const plan = useQuery({
    ...projectPlanQuery(project, { changes: [{ op: "restart", workload }] }),
    enabled: changed && rolled.has(service.kind),
  })
  if (service.kind === "CronJob" && changes.some((c) => replaces.has(c.op) || c.op === "editTask"))
    return t("draft.nextRun")
  if (changes.length > 0 && changes.every((change) => quiet.has(change.op))) {
    const scale = changes.find((change) => change.op === "scale")
    return scale ? t("draft.scales", scale.replicas) : t("draft.noRestart")
  }
  if (!changed) return undefined
  const rollout = plan.data?.preview.rollouts.find(
    (r) => r.workload.kind === workload.kind && r.workload.name === workload.name,
  )
  if (!rollout || rollout.strategy === "OnDelete") return undefined
  return t(rollout.downtime ? "draft.interrupts" : "draft.rolls")
}
