import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import type { PublicRoute } from "@/model/service"

/** Distinct host names, and how many of them serve plain HTTP. */
export function domainsLead(routes: PublicRoute[]): { hosts: number; plain: number } {
  const hosts = new Map<string, boolean>()
  for (const route of routes)
    if (route.host) hosts.set(route.host, (hosts.get(route.host) ?? false) || route.https === false)
  return { hosts: hosts.size, plain: [...hosts.values()].filter(Boolean).length }
}

const isPlain = (route: PublicRoute) => Boolean(route.host) && route.https === false

/** Hosts without HTTPS first; otherwise in the order the routes list them. */
export const plainFirst = (routes: PublicRoute[]) =>
  routes.toSorted((a, b) => Number(isPlain(b)) - Number(isPlain(a)))

export function filterRoutes(routes: PublicRoute[], query: string): PublicRoute[] {
  const needle = query.trim().toLowerCase()
  if (!needle) return routes
  return routes.filter((route) =>
    [route.host, route.path].some((text) => text?.toLowerCase().includes(needle)),
  )
}

type DomainCheck = Schemas.DomainCheck

export interface DnsRecord {
  type: "A" | "AAAA" | "CNAME"
  name: string
  value: string
}

const isIp = (address: string) => /^\d{1,3}(\.\d{1,3}){3}$/.test(address) || address.includes(":")

/** The records that send `name` to `target`: an A or AAAA record per address, or one CNAME to
 * the first host name, since a name with a CNAME can have no other record. */
export function recordsFor(name: string, target: readonly string[]): DnsRecord[] {
  const ips = target.filter(isIp)
  if (ips.length > 0)
    return ips.map((value) => ({ type: value.includes(":") ? "AAAA" : "A", name, value }))
  const host = target[0]
  return host ? [{ type: "CNAME", name, value: host }] : []
}

/** The wildcard of a suffix that covers `host`: one label under it, as a DNS wildcard matches. */
export function wildcardFor(host: string, suffixes: readonly string[] = []): string | undefined {
  for (const suffix of suffixes) {
    const label = host.endsWith(`.${suffix}`) ? host.slice(0, -(suffix.length + 1)) : undefined
    if (label && !label.includes(".")) return `*.${suffix}`
  }
  return undefined
}

/** sslip.io and nip.io names resolve to the address they carry, with no record to add. */
export const isSslip = (host: string) => new RegExp(rules.SslipName.pattern).test(host)

/** What a domain's DNS needs, Vercel-style: fine, or the records to add and why. */
export type DnsSetup =
  | { as: "valid" }
  | { as: "missing"; records: DnsRecord[] }
  | { as: "elsewhere"; records: DnsRecord[]; resolved: string[] }
  | { as: "name"; resolved: string[] }
  | { as: "unknown"; records: DnsRecord[] }

export function dnsSetup(host: string, check: DomainCheck, suffixes?: readonly string[]): DnsSetup {
  if (check.dns === "pointsHere") return { as: "valid" }
  if (check.readAsAddress && check.dns === "elsewhere")
    return { as: "name", resolved: check.resolved ?? [] }
  const records = recordsFor(wildcardFor(host, suffixes) ?? host, check.target)
  if (check.dns === "missing") return { as: "missing", records }
  if (check.dns === "elsewhere") return { as: "elsewhere", records, resolved: check.resolved ?? [] }
  return { as: "unknown", records }
}

export const isGateway = (route: Schemas.Route) => route.origin.kind === "HTTPRoute"

export const servedByTraefik = (route: Schemas.Route) =>
  !route.class || route.class.includes("traefik")

/** The route, if its access settings can be read: on an Ingress, redirects and passwords are
 * Traefik middlewares, which only an Ingress that Traefik serves can list. An HTTPRoute redirects
 * with a filter. */
export function withAccess(route?: Schemas.Route): Schemas.Route | undefined {
  return route && (isGateway(route) || servedByTraefik(route)) ? route : undefined
}

/** Whether a row opens the access drawer. A rule without a host still has its Ingress's password
 * and allow list; an HTTPRoute has neither, and a redirect needs a host. */
export const opensAccess = (route: Schemas.Route, host?: string | null) =>
  Boolean(host) || !isGateway(route)
