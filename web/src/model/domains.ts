import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { stopsAtReady } from "@/model/overview"
import type { PublicRoute } from "@/model/service"

/** One domain of an Ingress or HTTPRoute, with every path of it that leads to the service. */
export interface DomainEntry extends PublicRoute {
  key: string
  paths: PublicRoute[]
}

export function domainEntries(routes: PublicRoute[]): DomainEntry[] {
  const entries = new Map<string, DomainEntry>()
  for (const route of routes) {
    const key = `${route.ingress}/${route.host ?? ""}`
    const entry = entries.get(key)
    if (entry) entry.paths.push(route)
    else entries.set(key, { ...route, key, paths: [route] })
  }
  return [...entries.values()]
}

/** How a link names a domain's page: `*` is an Ingress's rules for any host, and the route is named
 * only where another one serves the same host. */
export const domainPlace = (entry: DomainEntry, entries: DomainEntry[]) => ({
  domain: entry.host ?? "*",
  route: entries.some((e) => e !== entry && e.host === entry.host) ? entry.ingress : undefined,
})

export const entryAt = (entries: DomainEntry[], domain?: string, route?: string) =>
  entries.find((e) => (e.host ?? "*") === domain && (!route || e.ingress === route))

const isPlain = (route: PublicRoute) => Boolean(route.host) && route.https === false

/** Hosts without HTTPS first; otherwise in the order the routes list them. */
export const plainFirst = <R extends PublicRoute>(routes: R[]) =>
  routes.toSorted((a, b) => Number(isPlain(b)) - Number(isPlain(a)))

export function filterDomains(entries: DomainEntry[], query: string): DomainEntry[] {
  const needle = query.trim().toLowerCase()
  if (!needle) return entries
  return entries.filter(({ host, paths }) =>
    [host, ...paths.map((route) => route.path)].some((text) =>
      text?.toLowerCase().includes(needle),
    ),
  )
}

type DomainCheck = Schemas.DomainCheck

export interface DnsRecord extends Schemas.DnsRecord {
  name: string
}

/** The records the server says a domain should have, for `name`, in their order. */
export const recordsFor = (name: string, records: readonly Schemas.DnsRecord[]): DnsRecord[] =>
  records.map((record) => ({ ...record, name }))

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

/** What a domain's DNS needs: its records, and what the last lookup found. */
export type DnsSetup =
  | { as: "found"; records: DnsRecord[] }
  | { as: "missing"; records: DnsRecord[] }
  | { as: "elsewhere"; records: DnsRecord[]; resolved: string[] }
  | { as: "name"; resolved: string[] }
  | { as: "unknown"; records: DnsRecord[]; resolved: string[] }

/** Whether the person still has to look at the domain's DNS record. A name that carries a wrong
 * address has no record to change. */
export const needsDns = (check: DomainCheck) =>
  check.dns !== "pointsHere" && !(check.readAsAddress && check.dns === "elsewhere")

export function dnsSetup(host: string, check: DomainCheck, suffixes?: readonly string[]): DnsSetup {
  if (check.readAsAddress && check.dns === "elsewhere")
    return { as: "name", resolved: check.resolved ?? [] }
  const records = recordsFor(wildcardFor(host, suffixes) ?? host, check.records)
  const resolved = check.resolved ?? []
  if (check.dns === "pointsHere") return { as: "found", records }
  if (check.dns === "missing") return { as: "missing", records }
  return { as: check.dns, records, resolved }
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

/** A Traefik Middleware of the project, as the object reader addresses it. */
export const middlewareAddress = (name: string) => ({
  group: "traefik.io",
  version: "v1alpha1",
  resource: "middlewares",
  name,
})

type Checked = Pick<Schemas.RouteTraceView, "address" | "via" | "status" | "hops">

/** The one that tells the most about the domain comes first. */
const rank = (route: Checked) =>
  route.status === "failed" ? (stopsAtReady(route) ? 1 : 0) : route.status === "unknown" ? 2 : 3

/** How a domain stands. The server checks each Service a route sends the domain to by itself, so a
 * broken one speaks for the domain, and one that only waits for the replicas comes after it. */
export const traceOf = <T extends Checked>(
  routes: T[],
  { host, ingress }: Pick<DomainEntry, "host" | "ingress">,
): T | undefined =>
  routes
    .filter((r) => r.address === (host ?? "*") && r.via.name === ingress)
    .toSorted((a, b) => rank(a) - rank(b))[0]

const domainName = /^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/

/** A domain as a person writes it, `*.Apps.example.com.` too, as the cluster keeps it. */
export const cleanDomain = (typed: string) =>
  typed.trim().toLowerCase().replace(/^\*\./, "").replace(/\.$/, "")

export const isDomain = (name: string) => domainName.test(name)

type Suffixes = readonly Schemas.SuffixCheck[]

/** Whether new services get only a name made from an IP address. */
export const isGenerated = (suffixes: Suffixes) =>
  suffixes.length === 1 && Boolean(suffixes[0]?.sslip)

/** The name new services can use without a DNS record: the one in use, the one from the install,
 * or one made from the cluster's address. */
export function generatedDomain({
  suffixes,
  default: installed,
  records,
}: Pick<Schemas.DomainsSetting, "suffixes" | "default" | "records">): string | undefined {
  const used = suffixes.find((s) => s.sslip)
  if (used) return used.movedTo ?? used.name
  const address = records.find((r) => r.type === "A" || r.type === "AAAA")?.value
  return (
    installed.find((name) => isSslip(name)) ??
    (address && `${address.replaceAll(/[.:]/g, "-")}.sslip.io`)
  )
}

const ipv4 = /^\d{1,3}(\.\d{1,3}){3}$/
const written = new Set(["", "A", "AAAA", "CNAME"])

/** The record type an address needs. A type that a person wrote, such as ALIAS, stays. */
export function recordType(type: string, value: string): string {
  if (!written.has(type)) return type
  if (ipv4.test(value)) return "A"
  if (value.includes(":")) return "AAAA"
  return value === "" ? type : "CNAME"
}

export function domainCheckLabel(loading: boolean, unread: boolean) {
  if (loading) return "domain.checking"
  return unread ? "domain.checkUnread" : "domain.unknown"
}
