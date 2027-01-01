// How a service stands: its release, its addresses, and what is wrong with either.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { rolloutQuery } from "@/api/queries/deployments"
import { traceQuery } from "@/api/queries/networking"
import { useVerdicts } from "@/components/browser-check"
import { isHealthy, isTask, needsAttention, statusOf, type Service } from "@/model/service"
import { useFailure } from "@/routes/service/failure"

type Trace = Pick<UseQueryResult<Schemas.ServiceTrace>, "data" | "dataUpdatedAt">

/** What `verdictOf` says of each address. */
export function useDomainVerdicts({ data, dataUpdatedAt }: Trace) {
  const problems = data?.routes.flatMap((route) => route.problem ?? []) ?? []
  const verdict = useVerdicts(problems, dataUpdatedAt)
  return ({ problem }: Schemas.RouteTraceView) => (problem ? verdict(problem) : "problem")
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
  const verdict = useDomainVerdicts(trace)
  return {
    rollout,
    trace,
    /** What is wrong with the service, worst first; a domain's trouble is shown with the domain. */
    problems: [...(service.diagnoses ?? []), ...(trace.data?.diagnoses ?? [])],
    /** The domains with something wrong that this browser does not reach. */
    domains: (trace.data?.routes ?? []).filter(
      (route) =>
        route.kind === "domain" &&
        (route.health === "fail" || route.health === "warn") &&
        verdict(route) === "problem",
    ),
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
  const held = rollout?.news ? rollout.rollback : undefined
  return { plan: failure?.rollback ?? held ?? undefined, pending: pending || reading }
}
