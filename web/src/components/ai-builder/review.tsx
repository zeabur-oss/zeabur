import { useProjectTitle } from "@/components/members/access"
import type { AiPlan, AiRequest } from "@/api/ai-builder"
import { useT } from "@/i18n"
import { providerName } from "@/model/ai-builder"

const changes = ["enable", "replace", "disable", "cleanUp"] as const

/** What a plan does, by what changes in the projects. */
export function PlanLines({ plan, request }: { plan: AiPlan; request: AiRequest }) {
  const t = useT()
  const title = useProjectTitle()
  if (plan.writes.length === 0) return <p>{t("members.plan.nothing")}</p>
  const builder = plan.writes.some(({ target }) => target.kind === "ClusterBuilder")
  const lines = changes.flatMap((change) => {
    const names = plan.projects.filter((p) => p.change === change).map((p) => title(p.project))
    return names.length > 0 ? [t(`aiBuilder.plan.${change}`, t("common.list", names))] : []
  })
  return (
    <ul className="flex flex-col gap-1.5 type-body">
      {builder && request.op === "set" ? (
        <li>{t("aiBuilder.plan.model", providerName(request.provider), request.model)}</li>
      ) : null}
      {lines.map((line) => (
        <li key={line}>{line}</li>
      ))}
    </ul>
  )
}
