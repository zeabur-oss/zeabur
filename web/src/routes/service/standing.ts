// How a service stands: its release, its addresses, and what is wrong with either.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { rolloutQuery, traceQuery } from "@/api/queries"
import { useBrowserChecks, useVerdicts } from "@/components/browser-check"
import { problemsByDomain, unreachedHere } from "@/model/address-reach"
import { overviewOf, rolloutShown, type Overview } from "@/model/overview"
import { isHealthy, isTask, needsAttention, statusOf, type Service } from "@/model/service"
import { useFailure } from "@/routes/service/failure"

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

/** The release under way, read while `asks`. After that, the last answer no longer holds. */
export function useRollout(project: string, service: Service, asks: boolean) {
  const { data, isPending, dataUpdatedAt, error } = useQuery({
    ...rolloutQuery(project, service.kind, service.name),
    enabled: asks,
  })
  return { dataUpdatedAt, error, rollout: asks ? data : undefined, pending: asks && isPending }
}

export function useStanding(project: string, service: Service) {
  // A service that is fine has no release under way, and a task never has one.
  const releases = !isTask(service.kind) && !isHealthy(statusOf(service))
  const { rollout } = useRollout(project, service, releases)
  const trace = useQuery(traceQuery(project, service.kind, service.name))
  const routes = trace.data?.routes ?? []
  const said = overviewOf(
    {
      diagnoses: service.diagnoses,
      stopped: service.replicas?.desired === 0,
      replicas: service.replicas,
    },
    rollout,
    routes,
  )
  const { ofDomains, others } = useDomainProblems(trace, said.waiting)
  return {
    rollout,
    trace,
    said,
    /** What is wrong with the service, worst first; a domain's trouble is shown with the domain. */
    problems: [...(service.diagnoses ?? []), ...others],
    ofDomains,
  }
}

/** Why the service stands as it does, and what else is known when that is not. */
export function useCause(project: string, service: Service) {
  // A state that is fine is not explained by what is wrong beside it, such as an address.
  const cause = isHealthy(statusOf(service)) ? undefined : service.diagnoses?.[0]
  return { cause, ...useFailure(project, service, cause?.causeUnknown === true) }
}

/** The changes that go back to the version before, while the service fails after a deployment and
 * no smaller fix is known. */
export function useGoBack(project: string, service: Service) {
  const { cause, failure, pending } = useCause(project, service)
  const failing = needsAttention(statusOf(service)) && !isTask(service.kind)
  const { rollout, pending: reading } = useRollout(project, service, failing)
  if (!failing || cause?.portFix != null) return { pending: false }
  const held =
    rolloutShown(rollout, service.diagnoses ?? []).as === "none" ? undefined : rollout?.rollback
  return { plan: failure?.rollback ?? held ?? undefined, pending: pending || reading }
}
