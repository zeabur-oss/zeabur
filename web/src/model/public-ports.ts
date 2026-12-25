import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import type { Endpoint } from "@/model/service"

const EXTERNAL = rules["PublicPortChange.external"]

/** Whether the Service is one that a public port made, and so can be closed. */
export const isOpened = (e: Endpoint): boolean => !!e.opens

/** A port as a sentence names it: `53`, or `53/UDP` when it is not TCP. */
export const portName = (port: number, protocol: Schemas.TransportProtocol): string =>
  protocol === "TCP" ? String(port) : `${port}/${protocol}`

/** A Service port that a public port can open. */
export interface PortChoice {
  value: string
  label: string
  from: string
  port: number
  protocol: Schemas.TransportProtocol
}

/** The ports of `endpoints` that no public port in `open` opens yet. */
export function portChoices(endpoints: Endpoint[], open: Endpoint[]): PortChoice[] {
  const isOpen = (from: string, { port, transport }: Schemas.Port) =>
    open.some(
      ({ opens }) => opens?.service === from && opens.port === port && opens.protocol === transport,
    )
  return endpoints.flatMap((e) =>
    e.ports
      .filter((p) => !isOpen(e.name, p))
      .map((p) => ({
        value: `${e.name}/${p.port}/${p.transport}`,
        label: `${e.name}:${p.port} ${p.transport === "TCP" ? p.protocol : p.transport}`,
        from: e.name,
        port: p.port,
        protocol: p.transport,
      })),
  )
}

/** The external port typed in `text`: `undefined` when empty, `NaN` when it is not a port. */
export function externalOf(text: string): number | undefined {
  const trimmed = text.trim()
  if (trimmed === "") return undefined
  const port = /^\d+$/.test(trimmed) ? Number(trimmed) : Number.NaN
  return port >= EXTERNAL.minimum && port <= EXTERNAL.maximum ? port : Number.NaN
}

/** The change that opens `choice`, on `external` when it is another port. */
export function openPortChange(
  workload: Schemas.WorkloadRef,
  choice: PortChoice,
  external: number | undefined,
): Schemas.Change {
  return {
    op: "publicPort",
    workload,
    service: choice.from,
    port: choice.port,
    protocol: choice.protocol,
    ...(external === undefined || external === choice.port ? {} : { external }),
  }
}
