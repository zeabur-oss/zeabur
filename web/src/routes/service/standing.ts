// How a service stands: its release, its addresses, and what is wrong with either.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { rolloutQuery, traceQuery } from "@/api/queries"
import { useBrowserChecks, useVerdicts } from "@/components/browser-check"
import { problemsByDomain, unreachedHere } from "@/model/address-reach"
import { overviewOf, type Overview } from "@/model/overview"
import { isTask, type Event, type Service } from "@/model/service"

type Trace = Pick<UseQueryResult<Schemas.ServiceTrace>, "data" | "dataUpdatedAt">

/** What is wrong with each domain, less what this browser proves wrong, and the domains only this
 * browser cannot reach. */
export function useDomainProblems(
  { data: trace, dataUpdatedAt }: Trace,
  waiting: Overview["waiting"],
) {
  const browser = useBrowserChecks()
  const routes = trace?.routes ?? []
  const diagnoses = trace?.diagnoses ?? []
  const verdict = useVerdicts(diagnoses, dataUpdatedAt)
  const checks = (address: string) => {
    const route = routes.find((r) => r.kind === "domain" && r.address === address)
    return browser(address, route?.hops.some((h) => h.step === "certificate") ?? false)
  }
  return {
    ...problemsByDomain(
      diagnoses.filter((d) => verdict(d) === "problem"),
      routes,
    ),
    unreached: new Set(unreachedHere(routes, waiting, checks).map((r) => r.address)),
  }
}

export function useStanding(project: string, service: Service, events: Event[]) {
  const task = isTask(service.kind)
  const rollout = useQuery({
    ...rolloutQuery(project, service.kind, service.name),
    enabled: !task,
  })
  const trace = useQuery(traceQuery(project, service.kind, service.name))
  const routes = trace.data?.routes ?? []
  const said = overviewOf(
    {
      diagnoses: service.diagnoses,
      stopped: service.replicas?.desired === 0,
      replicas: service.replicas,
    },
    task ? undefined : rollout.data,
    routes,
    events,
  )
  const { ofDomains, others, unreached } = useDomainProblems(trace, said.waiting)
  return {
    rollout: rollout.data,
    trace,
    said,
    /** What is wrong with the service, worst first; a domain's trouble is shown with the domain. */
    problems: [...(service.diagnoses ?? []), ...others],
    ofDomains,
    /** The addresses only this browser cannot reach. */
    unreached,
  }
}
