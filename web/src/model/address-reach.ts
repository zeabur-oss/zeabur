// What this browser adds to the server's answer about an address.
import type { Schemas } from "@/api/client"
import type { BrowserCheck } from "@/model/browser-check"

type Diagnosis = Schemas.Diagnosis
type Route = Schemas.RouteTraceView

/** Whether an address only waits for its service, so that nothing about the address is said. */
export const waits = (route?: Route) =>
  route?.state === "waitsForService" || route?.state === "stopped" || route?.state === "noReplica"

/** Whether `d` is a problem, given the browser's check of a domain only a browser can settle.
 * Until the first check ends nobody knows. */
export function verdictOf(
  d: Diagnosis,
  checks: (address: string) => BrowserCheck | undefined,
): "problem" | "works" | "checking" {
  if (d.browserCheck == null) return "problem"
  const check = checks(d.browserCheck)
  const said = !check || check.state === "checking" ? check?.last : check.state
  if (!said) return "checking"
  return said === "reachable" ? "works" : "problem"
}

/** The address a diagnosis is about, for its checks and the change that fixes it. */
export function routeOf(d: Diagnosis, routes: Route[]): Route | undefined {
  const { address, endpoint } = d.cause.params ?? {}
  return (
    routes.find((r) => r.address === address) ??
    routes.find((r) => r.fix && r.via.kind === "Service" && r.via.name === endpoint)
  )
}
