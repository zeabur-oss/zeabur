// A database or object store that people outside the cluster connect to: a public port of the
// Service its connection string names.
import type { Schemas } from "@/api/client"
import { badAddresses, isAddress, splitAddresses } from "@/model/ip-limits"
import { addressRows } from "@/model/port-addresses"
import { externalOf } from "@/model/public-ports"
import type { ObjectAddress } from "@/api/queries"
import type { Endpoint } from "@/model/service"

export type Internet = Schemas.InternetAccess
export type Opening = Extract<Internet, { type: "offered" }>

/** Where it is reached inside the cluster. */
export interface Inside {
  host: string
  port: number
}

const serviceOf = (c: Inside) => c.host.split(".")[0] ?? c.host

/** The Service that opens `inside` to the internet, while one does. */
export const openedOf = (endpoints: Endpoint[], inside: Inside): Endpoint | undefined =>
  endpoints.find((e) => e.opens?.service === serviceOf(inside) && e.opens.port === inside.port)

export interface Address {
  host: string
  port: number
}

/** The host and port of `address`; an IPv6 host keeps its brackets. */
function split(address: string): Address {
  const at = address.lastIndexOf(":")
  return { host: address.slice(0, at), port: Number(address.slice(at + 1)) }
}

/** The addresses clients outside connect to: the load balancer's, or the servers' while it has
 * none. `waiting` says what stands in for the load balancer's address. */
export function outsideOf(e: Endpoint): {
  addresses: Address[]
  port: number
  waiting?: { nodePort?: number }
} {
  const port = e.ports[0]
  if (!port) return { addresses: [], port: 0, waiting: {} }
  const of = (kind: Schemas.PortAddressKind) =>
    addressRows(e, port).flatMap((row) => (row.kind === kind ? row.addresses.map(split) : []))
  const balanced = of("loadBalancer")
  if (balanced.length > 0) return { addresses: balanced, port: port.port }
  const nodePort = port.nodePort ?? undefined
  return { addresses: of("node"), port: nodePort ?? port.port, waiting: { nodePort } }
}

/** A range as a person types it: one address without its prefix. */
const typed = (range: string) => range.replace(range.includes(":") ? /\/128$/ : /\/32$/, "")

/** The addresses that may connect; empty for any. */
export const rangesOf = (opened: Endpoint | undefined): string[] =>
  (opened?.opens?.sources?.ranges ?? []).map(typed)

/** Whether `host` is an IP address, not a name. */
export const isIp = (host: string) => host.startsWith("[") || isAddress(host)

export interface Form {
  external: string
  ranges: string
}

export const formOf = (inside: Inside, opened: Endpoint | undefined): Form => ({
  external: String(opened?.ports[0]?.port ?? inside.port),
  ranges: rangesOf(opened).join("\n"),
})

/** What is wrong with the form: the external port, or entries that are no address. */
export function problemsOf(form: Form) {
  const external = externalOf(form.external)
  return {
    external: external === undefined || Number.isNaN(external),
    ranges: badAddresses(splitAddresses(form.ranges)),
  }
}

const rootOf = ({ name, ...resource }: ObjectAddress): Schemas.RootRef => ({ name, resource })

export function openChange(root: ObjectAddress, opening: Opening, form: Form): Schemas.Change {
  const external = externalOf(form.external)
  const sourceRanges = splitAddresses(form.ranges)
  return {
    op: "publicPort",
    root: rootOf(root),
    service: opening.service,
    port: opening.port,
    ...(external === undefined || external === opening.port ? {} : { external }),
    ...(sourceRanges.length > 0 ? { sourceRanges } : {}),
  }
}

export const closeChange = (root: ObjectAddress, inside: Inside): Schemas.Change => ({
  op: "publicPort",
  root: rootOf(root),
  service: serviceOf(inside),
  port: inside.port,
  remove: true,
})
