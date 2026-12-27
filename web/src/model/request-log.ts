// The requests to a service one by one, from `GET /projects/{p}/services/{kind}/{name}/logs/requests`:
// what narrows the list, and what it says when it is empty.
import type { Schemas } from "@/api/client"
import { updateOf } from "@/model/component-state"
import type { Service } from "@/model/service"
import type { Range } from "@/model/usage"

export type ServiceRequest = Schemas.ServiceRequest

export const requestClasses = ["2xx", "3xx", "4xx", "5xx"] as const
export type RequestClass = (typeof requestClasses)[number]

/** The response times to choose from, in milliseconds. */
export const slowerThan = [100, 500, 1000, 5000] as const
export type SlowerThan = (typeof slowerThan)[number]

/** The request whose surrounding logs show. */
export type AroundRequest = Pick<ServiceRequest, "startedAt" | "endedAt" | "method" | "path"> & {
  /** Absent for a WebSocket connection. */
  status?: number
}

export interface RequestSearch {
  source?: "requests" | "events"
  /** `1h` when absent, and unused with `from` and `to`. */
  range?: Range
  from?: string
  to?: string
  status?: RequestClass
  search?: string
  slowerThan?: SlowerThan
  request?: AroundRequest
}

/** The requests loaded first, and with each press of the button below them. */
export const PAGE = 100
/** The most the server lists. */
export const MOST = 1000

export function listParams(
  { range, from, to, status, search, slowerThan }: RequestSearch,
  limit: number,
): Schemas.GetServiceRequestLogParams {
  const time = from && to ? { from, to } : { range: range ?? "1h" }
  return { ...time, status, search, slowerThan, limit }
}

/** The list for a point of the charts, which stands for the `step` seconds before it. */
export const stepBefore = (seconds: number, step: number) => ({
  from: new Date((seconds - step) * 1000).toISOString(),
  to: new Date(seconds * 1000).toISOString(),
})

/** The longest response time to choose that still leaves requests as slow as `p95`. */
export const slowest = (p95: number | null | undefined): SlowerThan | undefined =>
  slowerThan.findLast((choice) => choice < (p95 ?? 0) * 1000)

export const AROUND_SECONDS = 10

/** From `AROUND_SECONDS` before a request to as long after it. */
export const around = ({ startedAt, endedAt }: AroundRequest) => ({
  from: new Date(Date.parse(startedAt) - AROUND_SECONDS * 1000).toISOString(),
  to: new Date(Date.parse(endedAt) + AROUND_SECONDS * 1000).toISOString(),
})

/** Why a list is empty. `outdated`: Traefik has an update, and before it may not say which service
 * a request was for. `elsewhere`: the cluster has only the Traefik its distribution brings, or none,
 * and that one records no requests. */
export type NoRequests = "no-match" | "no-domain" | "outdated" | "elsewhere" | "none"

export function whyNoRequests(
  { status, search, slowerThan }: RequestSearch,
  service: Pick<Service, "routeNames">,
  capabilities: Schemas.CapabilityList | undefined,
): NoRequests {
  if (status || search || slowerThan) return "no-match"
  if (service.routeNames.length === 0) return "no-domain"
  if (!capabilities) return "none"
  const traefik = capabilities.items
    .flatMap((capability) => capability.installations)
    .filter((installation) => installation.component === "traefik")
  const added = traefik.find(({ source }) => source !== "k3s" && source !== "rke2")
  if (!added) return "elsewhere"
  return added.outdated || updateOf(added) ? "outdated" : "none"
}

/** The names of the status codes people meet most, as HTTP gives them (RFC 9110). */
const REASONS: Record<number, string> = {
  200: "OK",
  201: "Created",
  202: "Accepted",
  204: "No Content",
  206: "Partial Content",
  301: "Moved Permanently",
  302: "Found",
  303: "See Other",
  304: "Not Modified",
  307: "Temporary Redirect",
  308: "Permanent Redirect",
  400: "Bad Request",
  401: "Unauthorized",
  403: "Forbidden",
  404: "Not Found",
  405: "Method Not Allowed",
  408: "Request Timeout",
  409: "Conflict",
  410: "Gone",
  413: "Content Too Large",
  415: "Unsupported Media Type",
  422: "Unprocessable Content",
  429: "Too Many Requests",
  500: "Internal Server Error",
  501: "Not Implemented",
  502: "Bad Gateway",
  503: "Service Unavailable",
  504: "Gateway Timeout",
}

export const statusText = (status: number) => [status, REASONS[status]].filter(Boolean).join(" ")
