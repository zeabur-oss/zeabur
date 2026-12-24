import { Link } from "@tanstack/react-router"
import { Fragment, useState } from "react"
import FileTextIcon from "~icons/ph/file-text"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { diagnosisAction } from "@/components/diagnoses"
import { FixerLine } from "@/components/origin"
import { ServiceIcon } from "@/components/service-icon"
import { ServiceStatus } from "@/components/status"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { originOf } from "@/model/origin"
import { problemCause } from "@/model/problems"
import {
  restartsOf,
  serviceId,
  serviceTitle,
  statusOf,
  worstPod,
  type Service,
} from "@/model/service"

/** Names a row lists before "+N". */
const NAMES = 2

/** One cause and the services it is about, as the project's document has them. */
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
  const [first] = services
  if (!first) return null
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-rule px-4 py-3 first:border-t-0">
      <ServiceIcon service={first} />
      <div className="flex min-w-60 flex-1 flex-col gap-1">
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          {services.length > 1 ? (
            <ServiceNames project={project} services={services} />
          ) : (
            <OneService project={project} service={first} />
          )}
        </div>
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          <span className="type-meta text-foreground">{problemCause(t, problem)}</span>
          <FixerLine fixer={originOf(problem.diagnosis).fixer} />
        </div>
      </div>
      <Steps
        project={project}
        diagnosis={problem.diagnosis}
        service={first}
        many={services.length > 1}
      />
    </li>
  )
}

function OneService({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const status = statusOf(service)
  const restarts = restartsOf(service)
  const facts = [
    status.desired !== undefined ? t("attention.ready", status.ready ?? 0, status.desired) : "",
    restarts > 0 ? t("pod.restarts", restarts) : "",
  ].filter(Boolean)
  return (
    <>
      <Link
        {...serviceLink(project, service)}
        className="truncate font-semibold hover:underline"
        translate="no"
      >
        {service.name}
      </Link>
      <ServiceStatus status={status} size="sm" />
      {facts.length > 0 ? (
        <span className="type-meta text-muted-foreground">{facts.join(t("common.sep"))}</span>
      ) : null}
    </>
  )
}

function ServiceNames({ project, services }: { project: string; services: Service[] }) {
  const t = useT()
  const [expanded, setExpanded] = useState(false)
  const names = expanded ? services : services.slice(0, NAMES)
  const hidden = services.length - names.length
  return (
    <>
      <span className="font-semibold">{t("attention.services", services.length)}</span>
      {services[0] ? <ServiceStatus status={statusOf(services[0])} size="sm" /> : null}
      <span className="min-w-0 type-meta text-muted-foreground">
        {names.map((service, i) => (
          <Fragment key={serviceId(service)}>
            {i > 0 ? t("common.sep") : null}
            <Link
              {...serviceLink(project, service)}
              className="hover:text-foreground hover:underline"
              translate="no"
            >
              {serviceTitle(service)}
            </Link>
          </Fragment>
        ))}
        {hidden > 0 ? (
          <button
            type="button"
            onClick={() => setExpanded(true)}
            aria-label={t("attention.moreOf", hidden)}
            className="ml-1.5 rounded hover:text-foreground hover:underline"
          >
            {t("attention.more", hidden)}
          </button>
        ) : null}
      </span>
    </>
  )
}

/** The step that fixes it, and for one service the logs beside it. */
function Steps({
  project,
  diagnosis,
  service,
  many,
}: {
  project: string
  diagnosis: Schemas.Diagnosis
  service: Service
  many: boolean
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const action = diagnosisAction(diagnosis, logs)
  const pod = action.pod ?? worstPod(service)?.name
  const button = buttonVariants({ variant: "outline", size: "sm" })
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-1.5">
      {action.tab === "logs" ? null : (
        <Link
          {...serviceLink(project, service, { tab: action.tab, pod: action.pod })}
          className={button}
        >
          {t(action.label)}
        </Link>
      )}
      {logs && (!many || action.tab === "logs") ? (
        <Link
          {...serviceLink(project, service, { tab: "logs", pod })}
          className={button}
          aria-label={t("attention.logsOf", pod ?? service.name)}
        >
          <FileTextIcon aria-hidden="true" data-icon="inline-start" />
          {t("tab.logs")}
        </Link>
      ) : null}
    </div>
  )
}
