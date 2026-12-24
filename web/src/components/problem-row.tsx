import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { Reach } from "@/components/cluster-problem"
import { diagnosisAction } from "@/components/diagnoses"
import { FixerLine } from "@/components/origin"
import { Entry } from "@/components/section"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { useSentence, useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { originOf } from "@/model/origin"
import { problemCause } from "@/model/problems"

type ListedProblem = Schemas.ListedProblem

/** A problem of a project's services: the cause leads, then where it is, and one step that fixes
 * it. */
export function ServiceProblem({ problem, title }: { problem: ListedProblem; title: string }) {
  const t = useT()
  const [first] = problem.services
  if (!first) return null
  const write = useSentence()
  const { project } = first
  const { origin, fixer } = originOf(problem.diagnosis)
  const many = problem.services.length > 1
  return (
    <Entry
      health={problem.diagnosis.severity}
      title={
        many ? (
          problemCause(t, problem)
        ) : (
          <Link {...serviceLink(project, first)} className="hover:underline">
            {problemCause(t, problem)}
          </Link>
        )
      }
      action={<ProblemSteps diagnosis={problem.diagnosis} service={first} />}
    >
      <p className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 type-meta text-secondary">
        <Link
          to="/projects/$project"
          params={{ project }}
          className="max-w-full truncate hover:text-main hover:underline"
          translate="no"
        >
          {title}
        </Link>
        <span className="line-clamp-2">
          {origin === "unknown" ? write(problem.diagnosis.why) : t(`origin.${origin}`)}
        </span>
        {!many && first.restarts > 0 ? <span>{t("pod.restarts", first.restarts)}</span> : null}
        <FixerLine fixer={fixer} />
      </p>
      {many ? <Reach problem={problem} showProject={false} /> : null}
    </Entry>
  )
}

/** The step that fixes it, and the logs beside it when that step is not the logs. */
function ProblemSteps({
  diagnosis,
  service,
}: {
  diagnosis: Schemas.Diagnosis
  service: Schemas.AffectedService
}) {
  const t = useT()
  const { project } = service
  const logs = useLogsReadable(project)
  const step = diagnosisAction(diagnosis, logs)
  const pod = step.pod ?? diagnosis.pods[0]
  return (
    <>
      {logs && step.tab !== "logs" ? (
        <Link
          {...serviceLink(project, service, { tab: "logs", pod })}
          className={buttonVariants({ variant: "ghost", size: "sm" })}
          aria-label={t("attention.logsOf", pod ?? service.name)}
        >
          {t("tab.logs")}
        </Link>
      ) : null}
      <Link
        {...serviceLink(project, service, { tab: step.tab, pod: step.pod })}
        className={buttonVariants({ variant: "outline", size: "sm" })}
      >
        {t(step.label)}
      </Link>
    </>
  )
}
