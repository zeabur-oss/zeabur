// How a service's addresses are reached, from each address's trace and the browser's own check.
import type { Schemas } from "@/api/client"
import type { BrowserCheck } from "@/model/browser-check"
import type { Overview } from "@/model/overview"
import type { Health } from "@/model/service"
import { reachHealth, severity } from "@/model/severity"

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
  if (setup === "invalid") return said("invalid")
  if (route.status === "failed") return said("unreachable")
  if (setup === "pending") return said("issuing")
  const browser = checks(route.address)?.state
  if (browser === "reachable") return said("reachable", true)
  if (setup === "elsewhere") return said("elsewhere")
  return browser === "unreachable" ? said("unreachable", true) : said("unknown")
}

/** What a person must act on, worst first; the other states need nobody. */
const troubles = new Map([
  ["invalid", "notSetUp"],
  ["unreachable", "unreachable"],
  ["elsewhere", "elsewhere"],
] as const satisfies [Reach["as"], string][])

export interface AddressTrouble {
  route: Route
  what: "notSetUp" | "unreachable" | "elsewhere"
  tone: Health
}

/** The addresses someone must act on, worst first. One that only waits on a cause said elsewhere
 * is left out. */
export function addressTroubles(
  routes: Route[],
  waiting: Overview["waiting"],
  checks: Checks,
): AddressTrouble[] {
  const seen = routes
    .filter((route) => !waiting.has(route.address))
    .map((route) => ({ route, ...reachOf(route, checks) }))
  return [...troubles].flatMap(([as, what]) =>
    seen
      .filter((s) => s.as === as)
      .map(({ route, browser }) => ({
        route,
        what,
        tone: browser ? severity.dnsElsewhere : reachHealth[as],
      })),
  )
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
