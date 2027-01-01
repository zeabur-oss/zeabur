import { keepPreviousData, queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"
import { soon } from "@/api/query-client"

/** The Gateways a project's new HTTPRoute can attach to; `readable` is false when the person may
 * not list the cluster's Gateways. */
export const projectGatewaysQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "gateways"],
    queryFn: async ({ signal }) => await zeabur.listProjectGateways(project, { signal }),
    retry: false,
  })

/** The dates of the certificate in a project's `kubernetes.io/tls` Secret; never its key. */
export const certificateDatesQuery = (project: string, secret: string) =>
  queryOptions({
    queryKey: ["project", project, "certificate", secret],
    queryFn: async ({ signal }) => await zeabur.getCertificateDates(project, secret, { signal }),
    retry: false,
  })

/** Each domain and private address of a service, followed hop by hop. */
export const traceQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "trace", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.traceService(project, kind.toLowerCase(), name, { signal }),
    // A new domain works once its DNS record and its certificate are there; no object tells.
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.routes.some((r) => r.status !== "ok"),
        [],
        15_000,
      ),
  })

export const networkPresetsQuery = (project: string, service: string) =>
  queryOptions({
    queryKey: ["project", project, "network-presets", service],
    queryFn: async ({ signal }) =>
      await zeabur.listNetworkPolicyPresets(project, { service }, { signal }),
    staleTime: 60_000,
  })

/** The current uptime checks of the visible domains. */
export const uptimeQuery = (project: string, url: string[], shown: boolean) =>
  queryOptions({
    enabled: shown,
    queryKey: ["project", project, "uptime", url],
    queryFn: async ({ signal }) => await zeabur.getProjectUptime(project, { url }, { signal }),
    // One check a minute.
    staleTime: 60_000,
    refetchInterval: 60_000,
  })

/** What the regular check of one URL measured over a range. */
export const uptimeHistoryQuery = (
  project: string,
  url: string,
  range: "24h" | "7d",
  shown: boolean,
) =>
  queryOptions({
    enabled: shown,
    queryKey: ["project", project, "uptime-history", url, range],
    queryFn: async ({ signal }) =>
      await zeabur.getDomainUptimeHistory(project, { url, range }, { signal }),
    staleTime: 60_000,
    refetchInterval: 60_000,
    placeholderData: keepPreviousData,
  })

/** The address the ingress sees this browser come from. */
export const clientAddressQuery = queryOptions({
  queryKey: ["client-address"],
  queryFn: async ({ signal }) => await zeabur.getClientAddress({ signal }),
  staleTime: 60_000,
})

/** One request to the service's public address. It opens someone's site, so it is not repeated. */
export const siteResponseQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "response", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceResponse(project, kind.toLowerCase(), name, { signal }),
    staleTime: 60_000,
    retry: false,
  })
