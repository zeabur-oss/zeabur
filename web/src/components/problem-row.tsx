import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import { StatusDot } from "@/components/status"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { Reach } from "@/components/cluster-problem"
import { actionLink, diagnosisAction } from "@/components/diagnoses"
import { FixerLine } from "@/components/origin"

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
    <ListRow
      as="div"
      leading={<StatusDot health={problem.diagnosis.severity} />}
      title={
        many ? (
          problemCause(t, problem)
        ) : (
          <Link
            {...serviceLink(project, first)}
            data-slot="row-link"
            className={listRowLinkVariants()}
          >
            {problemCause(t, problem)}
          </Link>
        )
      }
      actions={<ProblemStep diagnosis={problem.diagnosis} service={first} />}
      description={
        <div className="flex min-w-0 flex-col gap-0.5">
          <p className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5">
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
        </div>
      }
    />
  )
}

/** The step that fixes it. */
function ProblemStep({
  diagnosis,
  service,
}: {
  diagnosis: Schemas.Diagnosis
  service: Schemas.AffectedService
}) {
  const t = useT()
  const { project } = service
  const step = diagnosisAction(diagnosis, useLogsReadable(project))
  return (
    <Link
      {...actionLink(project, service, step)}
      className={buttonVariants({ variant: "secondary" })}
    >
      {t(step.label)}
    </Link>
  )
}
