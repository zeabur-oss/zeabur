// How a service's addresses are reached, from each address's trace and the browser's own check.
import type { Schemas } from "@/api/client"
import type { BrowserCheck } from "@/model/browser-check"
import type { Overview } from "@/model/overview"
import type { reachHealth } from "@/model/severity"

type Diagnosis = Schemas.Diagnosis
type Route = Schemas.RouteTraceView
type Checks = (address: string) => BrowserCheck | undefined

interface Reach {
  as: keyof typeof reachHealth
  /** Only the browser saw it, so it holds for this network. */
  browser: boolean
}

/** Whether people reach `route`; a domain not set up yet says so in the words Networking uses. */
export function reachOf(route: Route, checks: Checks): Reach {
  const said = (as: Reach["as"], browser = false): Reach => ({ as, browser })
  if (route.status === "ok") return said("reachable")
  const setup = route.domain?.setup
  const unnamed = route.domain?.dns === "missing"
  if (setup === "invalid" && !unnamed) return said("invalid")
  if (route.status === "failed") return said("unreachable")
  if (setup === "pending") return said("issuing")
  const browser = checks(route.address)?.state
  if (browser === "reachable") return said("reachable", true)
  if (unnamed) return said("invalid")
  if (setup === "elsewhere") return said("elsewhere")
  return browser === "unreachable" ? said("unreachable", true) : said("unknown")
}

/** The addresses only this browser cannot reach: the server found nothing wrong with them. */
export const unreachedHere = (
  routes: Route[],
  waiting: Overview["waiting"],
  checks: Checks,
): Route[] =>
  routes.filter((route) => {
    const { as, browser } = reachOf(route, checks)
    return as === "unreachable" && browser && !waiting.has(route.address)
  })

/** The domain whose DNS record `d` is about. It may bring people to the service all the same, which
 * this browser can tell: a CDN or a proxy is in front, or only their own network knows the name. */
export const domainIn = (d: Diagnosis): string | undefined =>
  d.kind === "domain" ? d.cause.params?.address : undefined

/** Whether `d` is a problem, given the browser's check of its domain. Until the first check ends
 * nobody knows. */
export function verdictOf(d: Diagnosis, checks: Checks): "problem" | "works" | "checking" {
  const address = domainIn(d)
  if (address === undefined) return "problem"
  const check = checks(address)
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

/** Each domain's problem by its address, so that it is written with the domain and nowhere else,
 * and the problems about no domain. */
export function problemsByDomain(
  diagnoses: Diagnosis[],
  routes: Route[],
): { ofDomains: Map<string, Diagnosis>; others: Diagnosis[] } {
  const ofDomains = new Map<string, Diagnosis>()
  const others: Diagnosis[] = []
  for (const d of diagnoses) {
    const route = routeOf(d, routes)
    if (route?.kind === "domain" && !ofDomains.has(route.address)) ofDomains.set(route.address, d)
    else others.push(d)
  }
  return { ofDomains, others }
}

/** The order an address is worth showing in: one that works, one not known, one that does not,
 * and a wildcard, which opens nothing. */
function rankOf(route: Route): number {
  if (route.address.includes("*")) return 3
  if (route.status === "ok") return 0
  return route.status === "failed" || route.domain?.setup === "invalid" ? 2 : 1
}

/** The domains, the ones that work first, and the private addresses. The browser's checks do not
 * count, so an address keeps its place when one ends. */
export const addressesOf = (routes: Route[]): { domains: Route[]; privates: Route[] } => ({
  domains: routes.filter((r) => r.kind === "domain").toSorted((a, b) => rankOf(a) - rankOf(b)),
  privates: routes.filter((r) => r.kind !== "domain"),
})
