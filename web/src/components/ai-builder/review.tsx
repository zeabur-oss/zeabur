import { useProjectTitle } from "@/components/members/access"
import type { AiPlan, AiRequest } from "@/api/ai-builder"
import { issueText } from "@/components/ai-builder/outcome"
import { useT } from "@/i18n"
import { providerName } from "@/model/ai-builder"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"

const changes = ["enable", "replace", "disable", "cleanUp"] as const

export const planReady = ({ writes, projects }: AiPlan) =>
  writes.length > 0 && !projects.some((p) => p.problem)

/** What a plan does, by what changes in the projects. */
export function PlanLines({ plan, request }: { plan: AiPlan; request: AiRequest }) {
  const t = useT()
  const title = useProjectTitle()
  if (plan.writes.length === 0) return <p>{t("members.plan.nothing")}</p>
  const problems = plan.projects.flatMap((p) =>
    p.problem ? [{ project: p.project, issue: p.problem }] : [],
  )
  const builder = plan.writes.some(({ target }) => target.kind === "ClusterBuilder")
  const lines = changes.flatMap((change) => {
    const names = plan.projects.filter((p) => p.change === change).map((p) => title(p.project))
    return names.length > 0 ? [t(`aiBuilder.plan.${change}`, t("common.list", names))] : []
  })
  return (
    <>
      {problems.length > 0 ? (
        <Alert variant="warn">
          <AlertDescription>
            {problems.map(({ project, issue }) => (
              <p key={project}>{t("aiBuilder.inProject", title(project), issueText(t, issue))}</p>
            ))}
          </AlertDescription>
        </Alert>
      ) : null}
      <ul className="flex flex-col gap-1.5 type-body">
        {builder && request.op === "set" ? (
          <li>{t("aiBuilder.plan.model", providerName(request.provider), request.model)}</li>
        ) : null}
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </>
  )
}
