// A Docker Compose file, as the server reads it (`POST /projects/{p}/compose`), and the choices the
// person makes for its services.
import type { Schemas } from "@/api/client"
import type { Engine } from "@/model/databases"
import type { ProviderState } from "@/lib/status"

export type Conversion = Schemas.Conversion
export type ComposeService = Schemas.ComposeService
type Counterpart = Schemas.Counterpart

/** What an operator makes for a Compose service: a database engine, or object storage. */
export type Managed = Engine | "objectStorage"

const ENGINE: Record<Counterpart, Managed> = {
  postgresql: "postgresql",
  mysql: "mysql",
  mariadb: "mariadb",
  mongodb: "mongodb",
  dragonfly: "dragonfly",
  objectStorage: "objectStorage",
}

/** Why a database image stays a plain image. */
export type KeptReason = "notInstalled" | "unknown" | "role"

/** For each service with a counterpart: what Zeabur can create, or why not. */
export function managedOffer(
  service: ComposeService,
  operators: Partial<Record<Managed, ProviderState>>,
  mayCreate: (engine: Managed) => boolean,
): { engine: Managed } | { kept: KeptReason } | undefined {
  if (!service.counterpart || !service.image) return undefined
  const engine = ENGINE[service.counterpart]
  if (!mayCreate(engine)) return { kept: "role" }
  const state = operators[engine]
  if (state === "installed") return { engine }
  return { kept: state === "not-installed" ? "notInstalled" : "unknown" }
}

export interface ComposeChoices {
  /** Services made by an operator, by name; the others run their image. */
  managed: ReadonlySet<string>
  /** Services with a public domain, and the domain. */
  published: ReadonlyMap<string, string>
}

/** The services the plan makes as images: those with an image and no operator chosen. */
export const imageServices = (conversion: Conversion, choices: ComposeChoices) =>
  conversion.services.filter((s) => s.image && !choices.managed.has(s.name))

/** How a service an operator makes differs from its Compose service. */
export type Difference =
  | { kind: "version"; image: string; version: string }
  | { kind: "command" }
  | { kind: "ports"; from: number[]; to: number }
  | { kind: "volumes"; paths: string[]; gib: number }
  | { kind: "variables"; names: string[] }
  | { kind: "instances"; from: number; to: number }

/** What the operator's service does differently from the Compose service it replaces. */
export function differences(service: ComposeService): Difference[] {
  const target = service.managed
  if (!target) return []
  const out: Difference[] = []
  if (target.version)
    out.push({ kind: "version", image: service.image ?? "", version: target.version })
  if (service.command?.length || service.args?.length) out.push({ kind: "command" })
  if (service.ports.some((p) => p !== target.port))
    out.push({ kind: "ports", from: service.ports, to: target.port })
  if (service.volumes.length > 0)
    out.push({
      kind: "volumes",
      paths: service.volumes.map((v) => v.mountPath),
      gib: Number.parseInt(target.storage, 10),
    })
  if (service.variables.length > 0)
    out.push({ kind: "variables", names: service.variables.map((v) => v.name) })
  if (target.members !== service.replicas)
    out.push({ kind: "instances", from: service.replicas, to: target.members })
  return out
}

/** Keep a remembered domain only while its service can publish it. */
export function composeChoices(
  services: ComposeService[],
  managed: Set<string>,
  hosts: ReadonlyMap<string, string>,
): ComposeChoices {
  const published = new Map<string, string>()
  for (const service of services) {
    const host = hosts.get(service.name)
    if (host !== undefined && service.image && service.ports.length && !managed.has(service.name))
      published.set(service.name, host)
  }
  return { managed, published }
}

/** The import as one change, which the server opens into the services it creates. */
export const composeChange = (
  file: Schemas.ComposeRequest,
  choices: ComposeChoices,
): Schemas.Change => ({
  op: "compose",
  ...file,
  managed: [...choices.managed],
  published: Object.fromEntries(choices.published),
})
