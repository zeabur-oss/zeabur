import { useQueries, useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { traceQuery, uptimeQuery } from "@/api/queries"
import { checkFromBrowser } from "@/components/browser-check"
import { hasTls } from "@/components/route-trace"
import { traceOf, type DomainEntry } from "@/model/domains"
import { inParts } from "@/model/lists"
import { overviewOf } from "@/model/overview"
import { hostUrl, type Service } from "@/model/service"
import { uptimeState } from "@/model/uptime"
import { useDomainProblems } from "@/routes/service/standing"

type Route = Schemas.RouteTraceView

/** What each address waits for in the service, by the rule Overview uses. */
const waitingOf = (service: Service, routes: Route[]) =>
  overviewOf(
    {
      diagnoses: service.diagnoses,
      stopped: service.replicas?.desired === 0,
      replicas: service.replicas,
    },
    undefined,
    routes,
  ).waiting

/** The domain whose DNS block is open: the one the person chose, else the first without a
 * record. */
function openOf(chosen: string | undefined, entries: DomainEntry[], routes: Route[]) {
  if (chosen === "" || (chosen && entries.some((e) => e.host === chosen))) return chosen
  return entries.find((e) =>
    routes.some((r) => r.address === e.host && r.domain?.dns === "missing"),
  )?.host
}

/** The most URLs one request may ask about: `MAX_URLS` in `projects/uptime.rs`. */
const URLS_PER_REQUEST = 64

/** What each domain's uptime check says; nothing for a domain without one. */
function useUptime(project: string, entries: DomainEntry[], on: boolean) {
  const checked = entries.flatMap(({ host, https }) =>
    host && !host.includes("*") ? [{ host, url: hostUrl({ host, https }) }] : [],
  )
  const parts = inParts(checked, URLS_PER_REQUEST)
  const answers = useQueries({
    queries: parts.map((part) =>
      uptimeQuery(
        project,
        part.map(({ url }) => url),
        on,
      ),
    ),
  })
  const states = new Map(
    parts.flatMap((part, i) =>
      part.flatMap(({ host }, j) => {
        const data = answers[i]?.data
        const domain = data?.domains[j]
        return data && domain?.check ? [[host, uptimeState(data, domain)] as const] : []
      }),
    ),
  )
  return (host: string) => states.get(host)
}

/** The domains' states, which one's DNS block is open, and checking one again. Nothing is asked
 * unless `on`. */
export function useDomainStates(
  project: string,
  service: Service,
  entries: DomainEntry[],
  on: boolean,
) {
  const [chosen, setChosen] = useState<string>()
  const [checking, setChecking] = useState<string>()
  const [checked, setChecked] = useState<{ host: string; read: boolean }>()
  const trace = useQuery({ ...traceQuery(project, service.kind, service.name), enabled: on })
  const routes = trace.data?.routes.filter((r) => r.kind === "domain") ?? []
  const waiting = waitingOf(service, routes)
  const { ofDomains, unreached } = useDomainProblems(trace, waiting)
  const uptimeOf = useUptime(project, entries, on)
  const open = openOf(chosen, entries, routes)
  const check = async (host: string) => {
    const route = routes.find((r) => r.address === host)
    // The block stays open to say that the record was found.
    if (host === open) setChosen(host)
    if (route) checkFromBrowser(host, hasTls(route))
    setChecking(host)
    const { isError } = await trace.refetch()
    setChecking(undefined)
    setChecked({ host, read: !isError })
  }
  const checkedOf = (host?: string) => (checked?.host === host ? checked : undefined)
  return {
    trace,
    choose: setChosen,
    of: ({ host, ingress }: DomainEntry) => {
      const route = traceOf(routes, { host, ingress })
      return {
        route,
        waiting: route && waiting.get(route.address),
        problem: route && ofDomains.get(route.address),
        unreached: route !== undefined && unreached.has(route.address),
        uptime: host === undefined ? undefined : uptimeOf(host),
        ingressRecords: trace.data?.ingressRecords,
        loading: trace.isPending,
        checked: checkedOf(host),
        checking: host !== undefined && checking === host,
        onCheck: (name: string) => void check(name),
        dnsOpen: host !== undefined && open === host,
        onDns: (next: boolean) => setChosen(next ? host : ""),
      }
    },
  }
}

export type DomainState = ReturnType<ReturnType<typeof useDomainStates>["of"]>
