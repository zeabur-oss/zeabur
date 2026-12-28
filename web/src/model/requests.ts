// The requests Traefik sent to a service, from `GET /projects/{p}/services/{kind}/{name}/requests`.
import type { Schemas } from "@/api/client"
import { listItems, unreadError } from "@/lib/status"
import type { Service } from "@/model/service"
import { timesOf } from "@/model/usage"

export type ServiceRequests = Schemas.ServiceRequests

/** `idle`: requests were counted and there was none. */
export type RequestState =
  | "loading"
  | "disabled"
  | "denied"
  | "unreadable"
  | "counted"
  | "no-domain"
  | "missing"
  | "idle"

/** A minute shows up about two minutes late, so counting has stopped only after longer. */
const STOPPED_AFTER = 5 * 60

const seconds = (iso: string) => Math.floor(Date.parse(iso) / 1000)

/** When counting stopped, if it did. */
export function stoppedAt(data: ServiceRequests): string | undefined {
  const last = data.lastCounted
  if (!last) return undefined
  return seconds(data.end) - seconds(last) > STOPPED_AFTER ? last : undefined
}

export function requestState(
  data: ServiceRequests | undefined,
  requestFailed: boolean,
  service: Service,
): RequestState {
  if (!data) return requestFailed ? "unreadable" : "loading"
  if (data.historyUnavailable === "disabled-by-admin") return "disabled"
  if (data.historyUnavailable === "denied") return "denied"
  if (data.historyUnavailable === "unavailable" || unreadError(data.points)) return "unreadable"
  if (listItems(data.points)?.some((point) => point.requests > 0)) return "counted"
  if (service.routeNames.length === 0) return "no-domain"
  return data.lastCounted ? "idle" : "missing"
}

/** What the charts draw, on the range's times (Unix seconds). A step that was not counted is
 * `null`, and so is the share or duration of a step without a request. */
export function requestSeries(data: ServiceRequests) {
  const { times, indexOf } = timesOf(data)
  const empty = () => times.map((): number | null => null)
  const series = { perMinute: empty(), failed: empty(), p50: empty(), p95: empty() }
  const minutes = data.step / 60
  let requests = 0
  let serverErrors = 0
  const points = listItems(data.points) ?? []
  for (const point of points) {
    requests += point.requests
    serverErrors += point.serverErrors
    const at = indexOf(point.timestamp)
    if (at === undefined) continue
    series.perMinute[at] = point.requests / minutes
    if (point.requests > 0) series.failed[at] = point.serverErrors / point.requests
    series.p50[at] = point.latency.p50 ?? null
    series.p95[at] = point.latency.p95 ?? null
  }
  return {
    times,
    ...series,
    requests,
    serverErrors,
    average: points.length > 0 ? requests / (points.length * minutes) : 0,
  }
}

/** Whether there were requests and the site failed every one. */
export const allFailed = ({ requests, serverErrors }: { requests: number; serverErrors: number }) =>
  requests > 0 && serverErrors === requests

/** The requests of the last `minutes` that were counted, and those of them answered with a 5xx. */
export function lastMinutes(data: ServiceRequests, minutes: number) {
  const points = listItems(data.points) ?? []
  const newest = points.reduce((last, { timestamp }) => Math.max(last, seconds(timestamp)), 0)
  const recent = points.filter(({ timestamp }) => seconds(timestamp) > newest - minutes * 60)
  const sum = (of: "requests" | "serverErrors") => recent.reduce((n, point) => n + point[of], 0)
  return { requests: sum("requests"), serverErrors: sum("serverErrors") }
}
