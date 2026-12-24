// Each domain that people may not reach, on Networking: why, what to do, and every check on the way.
import type { Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { DiagnosisBody } from "@/components/diagnoses"
import { Domain, RouteState, routeUrl } from "@/components/route-trace"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { addressesOf } from "@/model/address-reach"
import type { Event, Service } from "@/model/service"
import { waitingWords } from "@/routes/service/addresses"
import { Group } from "@/routes/service/group"
import { useStanding } from "@/routes/service/standing"

export function DomainProblems({
  project,
  service,
  events,
}: {
  project: string
  service: Service
  events: Event[]
}) {
  const t = useT()
  const { trace, said, ofDomains, unreached } = useStanding(project, service, events)
  const { domains } = addressesOf(trace.data?.routes ?? [])
  const shown = domains.filter((r) => ofDomains.has(r.address) || r.status === "unknown")
  if (shown.length === 0) return null
  return (
    <Group id="domain-problems" title={t("net.toCheck")}>
      {shown.map((route) => (
        <div key={route.address} className="flex min-w-0 flex-col gap-1.5 px-4 py-3 type-body">
          <span className="flex min-w-0 items-center gap-1.5 text-sm font-medium">
            <Domain route={route} />
            {route.address.includes("*") ? null : (
              <CopyButton value={routeUrl(route)} of={route.address} />
            )}
          </span>
          <Checked
            project={project}
            service={service}
            route={route}
            problem={ofDomains.get(route.address)}
            waiting={waitingWords(t, said.waiting.get(route.address), service.name)}
            unreached={unreached.has(route.address)}
          />
        </div>
      ))}
    </Group>
  )
}

function Checked({
  project,
  service,
  route,
  problem,
  waiting,
  unreached,
}: {
  project: string
  service: Service
  route: Schemas.RouteTraceView
  problem?: Schemas.Diagnosis
  waiting?: string
  /** Only this browser cannot reach it. */
  unreached: boolean
}) {
  const t = useT()
  const write = useSentence()
  if (problem)
    return (
      <>
        <p className="flex items-baseline gap-1.5">
          <StatusDot health={problem.severity} className="shrink-0" />
          <span className="min-w-0 break-words">{write(problem.cause)}</span>
        </p>
        <DiagnosisBody
          d={problem}
          service={service}
          project={project}
          route={route}
          here="networking"
        />
      </>
    )
  return (
    <>
      <RouteState route={route} troubled={false} waiting={waiting} />
      {unreached ? (
        <p className="text-secondary">
          {t("common.sentences", [t("browserCheck.unreachableHint"), t("browserCheck.scope")])}
        </p>
      ) : null}
    </>
  )
}
