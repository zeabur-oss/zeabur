import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { projectPlanQuery } from "@/api/queries/projects"
import type { Draft, SaidEdit } from "@/components/plan/draft"
import { replacementKey } from "@/model/replace-effects"
import { bounded } from "@/components/plan/groups"
import { useT, type Translate } from "@/i18n"
import { partOrder } from "@/model/draft"
import { variableEdits } from "@/model/env-edit"
import type { Service } from "@/model/service"

/** What the draft changes: its variables by name, its settings with their values, and the tab of
 * every other edit. More than one are counted in the label. */
export function describeDraft(
  t: Translate,
  draft: Pick<Draft, "unsaid" | "said" | "count" | "withHeld">,
  service: Pick<Service, "containers">,
): { label?: string; edits: SaidEdit[] } {
  const edits = variableEdits(draft.withHeld(), service)
  const list = (names: string[]) => t("common.list", names)
  const variables =
    edits && t("draft.variables", list(edits.removed), list(edits.added), list(edits.changed))
  const tabs = partOrder
    .filter((p) => draft.unsaid.includes(p) && !(variables && p === "variables"))
    .map((p) => ({ name: t(`part.${p}`) }))
  const items = [...(variables ? [{ name: variables }] : []), ...draft.said]
  if (draft.count === 1 && items[0]) return { edits: [items[0]] }
  return { label: t("draft.count", draft.count), edits: [...items, ...tabs] }
}

type Op = Schemas.Change["op"]

/** These write the pod template, so the running replicas are replaced. */
const replaces = new Set<Op>([
  "env",
  "image",
  "resources",
  "probe",
  "startCommand",
  "securityProfile",
  "servers",
])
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
  // Variables have no say in how the replicas are replaced, and their values stay here.
  const planned = changes.filter(({ op }) => op === "scale" || (op !== "env" && replaces.has(op)))
  const restart = useReplacement(project, workload, changed, planned)
  if (service.kind === "CronJob" && changes.some((c) => replaces.has(c.op) || c.op === "editTask"))
    return { text: t("draft.nextRun"), expected: "quiet" } as const
  if (changes.length > 0 && changes.every((change) => quiet.has(change.op))) {
    const scale = changes.find((change) => change.op === "scale")
    return {
      text: scale ? t("draft.scales", scale.replicas) : t("draft.noRestart"),
      expected: "quiet",
    } as const
  }
  if (!changed || !restart) return undefined
  const paths = [...new Set(restart.paths)]
  const { text, rest } = bounded(t, paths)
  return {
    text: t("common.sentences", [
      restart.line,
      text ? t("restartAll.scratchPaths", text) : undefined,
    ]),
    expected: { workload, paths: paths.slice(0, paths.length - rest.length) },
  }
}

/** How the replicas are replaced once `changes`, such as another number of replicas, apply too. */
export function useReplacement(
  project: string,
  workload: Schemas.WorkloadRef,
  enabled = true,
  changes: Schemas.Change[] = [],
) {
  const t = useT()
  const plan = useQuery({
    ...projectPlanQuery(project, { changes: [...changes, { op: "restart", workload }] }),
    enabled: enabled && rolled.has(workload.kind),
  })
  const rollout = plan.data?.preview.rollouts.find(
    (r) => r.workload.kind === workload.kind && r.workload.name === workload.name,
  )
  if (!plan.data || !rollout || rollout.strategy === "OnDelete") return undefined
  const paths = plan.data.preview.dataLoss.flatMap((loss) =>
    loss.kind === "emptyDir" &&
    loss.workload?.kind === workload.kind &&
    loss.workload.name === workload.name
      ? (loss.mountPaths ?? [])
      : [],
  )
  return { line: t(replacementKey(rollout), workload.name), paths }
}
