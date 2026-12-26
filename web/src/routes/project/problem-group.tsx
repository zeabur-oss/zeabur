import { Collapsible, CollapsibleTrigger } from "@zeabur-oss/design-system/components/collapsible"
import { Link } from "@tanstack/react-router"
import { Fragment, useState } from "react"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { actionLink, diagnosisAction } from "@/components/diagnoses"
import { FixerLine } from "@/components/origin"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { originOf } from "@/model/origin"
import { problemCause } from "@/model/problems"
import { serviceId, serviceTitle, worstPod, type Service } from "@/model/service"
import { AttentionRow } from "@/components/attention-row"

/** Names a row lists before "+N". */
const NAMES = 2

/** One cause, the services it is about and the one step that leads to its fix. */
export function ProblemGroupRow({
  project,
  problem,
  services,
}: {
  project: string
  problem: Schemas.ListedProblem
  services: Service[]
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const [first] = services
  if (!first) return null
  const action = diagnosisAction(problem.diagnosis, logs)
  const pod = action.pod ?? (action.tab === "logs" ? worstPod(first)?.name : undefined)
  const cause = problemCause(t, problem)
  // A sentence that names the only service needs no second line with its name.
  const named = services.length === 1 && !!cause?.split(/[^\w.-]+/).includes(first.name)
  const fixer = originOf(problem.diagnosis).fixer
  return (
    <AttentionRow
      health={problem.diagnosis.severity}
      title={cause}
      detail={
        <span className="flex flex-wrap items-center gap-x-2.5 empty:hidden">
          {named ? null : <ServiceNames project={project} services={services} />}
          <FixerLine fixer={fixer} />
        </span>
      }
    >
      <Link
        {...actionLink(project, first, { ...action, pod })}
        className={buttonVariants({ variant: "secondary" })}
      >
        {t(action.label)}
      </Link>
    </AttentionRow>
  )
}

function ServiceNames({ project, services }: { project: string; services: Service[] }) {
  const t = useT()
  const [expanded, setExpanded] = useState(false)
  const names = expanded ? services : services.slice(0, NAMES)
  const hidden = services.length - names.length
  return (
    <span className="min-w-0">
      {names.map((service, i) => (
        <Fragment key={serviceId(service)}>
          {i > 0 ? t("common.sep") : null}
          <Link
            {...serviceLink(project, service)}
            className="hover:text-main hover:underline"
            translate="no"
          >
            {serviceTitle(service)}
          </Link>
        </Fragment>
      ))}
      {hidden > 0 ? (
        <Collapsible
          open={expanded}
          onOpenChange={setExpanded}
          render={<span className="inline-flex" />}
        >
          <CollapsibleTrigger aria-label={t("attention.moreOf", hidden)}>
            {t("attention.more", hidden)}
          </CollapsibleTrigger>
        </Collapsible>
      ) : null}
    </span>
  )
}
