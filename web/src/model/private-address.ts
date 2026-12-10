// What the form for a workload's private address knows before the server builds the Service
// (the `privateAddress` change): whether it can have one, and which port to suggest.
import type { Schemas } from "@/api/client"
import { builtContainers, runsLatest, type Build } from "@/model/builds"
import type { Service } from "@/model/service"

export type Exposure =
  | { can: true }
  /** `kind`: a Job or CronJob. `expressions`: its selector has `matchExpressions`. */
  | { can: false; why: "kind" | "expressions" }

export function exposureOf(service: Service): Exposure {
  const selector = service.selector
  if (!selector) return { can: false, why: "kind" }
  if (selector.expressions || Object.keys(selector.matchLabels).length === 0)
    return { can: false, why: "expressions" }
  return { can: true }
}

const running = (service: Service) => service.containers.filter((c) => !c.init)

/** The ports the containers declare, once each. */
function declaredPorts(service: Service): Schemas.ContainerPort[] {
  const seen = new Set<string>()
  return running(service)
    .flatMap((c) => c.ports ?? [])
    .filter((p) => {
      const key = `${p.port}/${p.protocol ?? "TCP"}`
      if (seen.has(key)) return false
      seen.add(key)
      return true
    })
}

/** The port the app likely answers on: its readiness probe's, else the first TCP port it
 * declares. */
export function likelyPort(service: Service): number | undefined {
  for (const container of running(service)) {
    const probe = container.probes?.readiness?.port
    if (!probe) continue
    if (/^\d+$/.test(probe)) return Number(probe)
    const named = container.ports?.find((p) => p.name === probe)
    if (named) return named.port
  }
  return declaredPorts(service).find((p) => !p.protocol)?.port
}

/** The TCP ports each running container's image declares (`EXPOSE`), lowest first, read from
 * the Build that made it. A container that runs an older image than the Build's newest is left
 * out, since the newest image's ports may not be the ones it listens on. */
export function imageDeclared(
  service: Service,
  builds: readonly Build[],
): { container: string; ports: number[] }[] {
  const running = new Set(service.containers.filter((c) => !c.init).map((c) => c.name))
  const out: { container: string; ports: number[] }[] = []
  for (const built of builtContainers(service, builds)) {
    if (!running.has(built.container) || runsLatest(built.image, built.build) !== true) continue
    const ports: number[] = []
    for (const spec of built.build.exposedPorts ?? []) {
      const [port = "", protocol = "tcp"] = spec.split("/")
      const number = Number(port)
      if (protocol.toLowerCase() === "tcp" && /^\d+$/.test(port) && isPort(number))
        ports.push(number)
    }
    out.push({ container: built.container, ports: ports.sort((a, b) => a - b) })
  }
  return out
}

/** The ports the service's images declare that it does not use yet: none of its containers
 * declares them and no Service has them. */
export function imagePorts(
  service: Service,
  builds: readonly Build[],
  endpoints: readonly { ports: readonly Pick<Schemas.Port, "port">[] }[] = [],
): number[] {
  const used = new Set([
    ...declaredPorts(service).map((p) => p.port),
    ...endpoints.flatMap((e) => e.ports.map((p) => p.port)),
  ])
  const declared = imageDeclared(service, builds).flatMap((d) => d.ports)
  return [...new Set(declared)].filter((port) => !used.has(port)).sort((a, b) => a - b)
}

export const isPort = (port: number) => Number.isInteger(port) && port >= 1 && port <= 65535
