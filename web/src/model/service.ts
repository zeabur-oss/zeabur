import type { Schemas } from "@/api/client"
import { WorkloadKind } from "@/api/zeabur"

export type Pod = Schemas.PodSummary
export type Service = Schemas.Service
export type Endpoint = Schemas.Endpoint
export type OpenedPort = Schemas.OpenedPort
export type Route = Schemas.Route
export type Network = Pick<Schemas.Project, "endpoints" | "routes">
export type Event = Schemas.EventView
export type Health = Schemas.Health
export type Role = Schemas.ServiceRole

/** A title for people. Links and writes always address the workload by kind and name. */
export function serviceTitle(service: Pick<Schemas.Service, "name" | "displayName" | "appName">) {
  return service.displayName ?? service.appName ?? service.name
}

export const serviceId = (service: { kind: string; name: string }) =>
  `${service.kind}/${service.name}`

/** The API reads any case, so links typed or copied from kubectl work; an unknown kind is kept. */
export const canonicalKind = (kind: string): string =>
  Object.values(WorkloadKind).find((known) => known.toLowerCase() === kind.toLowerCase()) ?? kind

/** An image reference read for display: the repository without its registry host, the tag, and the digest's hex. */
export function imageParts(image: string): { repository: string; tag?: string; digest?: string } {
  const [named = "", digest] = image.split("@")
  const segments = named.split("/")
  const first = segments[0] ?? ""
  if (segments.length > 1 && (first.includes(".") || first.includes(":") || first === "localhost"))
    segments.shift()
  const path = segments.join("/")
  const colon = path.lastIndexOf(":")
  return {
    repository: colon >= 0 ? path.slice(0, colon) : path,
    tag: colon >= 0 ? path.slice(colon + 1) : undefined,
    digest: digest?.replace(/^[^:]+:/, ""),
  }
}

/** The tag, else the digest's first 12 hex digits, else `latest`. */
export function imageTag(image?: string | null): string {
  if (!image) return ""
  const { tag, digest } = imageParts(image)
  return tag ?? digest?.slice(0, 12) ?? "latest"
}

/** An image change in words: the versions when only they differ, else both references. A digest
 * keeps its first 12 hex digits. */
export function imageDifference(
  before: string | undefined,
  after: string,
): { from?: string; to: string } {
  const read = (image: string) => {
    const ref = image.replace(/(@sha256:[0-9a-f]{12})[0-9a-f]+$/, "$1")
    const [, name = ref, tag, digest] = /^(.*?)(?::([^/@:]+))?(?:@(.+))?$/.exec(ref) ?? []
    return { ref, name, tag, digest }
  }
  const to = read(after)
  if (!before) return { to: to.ref }
  const from = read(before)
  const versioned = (image: typeof to) => image.tag !== undefined || image.digest !== undefined
  if (from.name !== to.name || !versioned(from) || !versioned(to))
    return { from: from.ref, to: to.ref }
  const retagged = from.tag !== undefined && to.tag !== undefined && from.tag !== to.tag
  const version = ({ tag, digest }: typeof to) =>
    retagged ? tag : [tag, digest].filter(Boolean).join("@")
  return { from: version(from), to: version(to) ?? to.ref }
}

export function volumesOf(service: Service): Schemas.Mount[] {
  const seen = new Set<string>()
  const out: Schemas.Mount[] = []
  for (const container of service.containers) {
    for (const mount of container.mounts) {
      if (mount.kind !== "PersistentVolumeClaim") continue
      const key = claimOf(mount)
      if (seen.has(key)) continue
      seen.add(key)
      out.push(mount)
    }
  }
  return out
}

export const claimOf = (mount: Schemas.Mount) => mount.object?.name ?? mount.claimName ?? mount.name

const byName = new WeakMap<readonly { name: string }[], Map<string, { name: string }>>()

function named<T extends { name: string }>(list: readonly T[], names: readonly string[]): T[] {
  let index = byName.get(list) as Map<string, T> | undefined
  if (!index) {
    index = new Map(list.map((item) => [item.name, item]))
    byName.set(list, index)
  }
  return names.flatMap((name) => index.get(name) ?? [])
}

export const endpointsOf = (network: Network, service: Service): Endpoint[] =>
  named(network.endpoints, service.endpointNames)

export const routesOf = (network: Network, service: Service): Route[] =>
  named(network.routes, service.routeNames)

export const podReason = (pod: Pod): string | undefined => pod.reason ?? undefined

/** Controllers that keep their replicas running, so a deleted pod is made again. A Job or CronJob
 * does not make a finished pod again. */
const replacing = new Set(["Deployment", "StatefulSet", "DaemonSet"])

/** The service whose replicas include the pod, when its controller makes a new one after a
 * delete. */
export const serviceOfPod = (services: Service[], pod: string): Service | undefined =>
  services.find(
    (service) =>
      replacing.has(service.kind) && service.pods.some((replica) => replica.name === pod),
  )

export const podHealth = (pod: Pod): Health => pod.health

export function worstPod(service: Pick<Service, "pods">): Pod | undefined {
  return (
    service.pods.find((pod) => pod.health === "fail") ??
    service.pods.find((pod) => !pod.ready && pod.phase !== "Succeeded") ??
    service.pods[0]
  )
}

/** Whether the error is in the log of the container's run before its last restart: the pod crashes
 * because of this container, and the run now is another one, or none yet. */
export function failedBefore(pod: Pod, container?: string): boolean {
  if (pod.cause !== "crashing" && pod.cause !== "outOfMemory") return false
  const statuses = pod.containerStatuses ?? []
  const status = statuses.find((c) => c.name === container)
  if (!status?.lastTermination || status.terminated) return false
  // The cause is the pod's. A container that is ready between two crashes is the last that ended.
  const ended = (c: Schemas.ContainerStatusSummary) =>
    Date.parse(c.lastTermination?.finishedAt ?? "") || 0
  return !status.ready || statuses.every((other) => ended(other) <= ended(status))
}

export const restartsOf = (service: Pick<Service, "pods">) =>
  service.pods.reduce((sum, pod) => sum + pod.restarts, 0)

/** The controller's count where there is one: during a rollout old and new pods overlap. */
export function replicaCounts(service: Service): {
  ready: number
  desired: number
} {
  return (
    service.replicas ?? {
      ready: service.pods.filter((pod) => pod.ready).length,
      desired: service.pods.length,
    }
  )
}

type StatusWord = Schemas.StatusWord

export interface Status {
  health: Health
  word: StatusWord
  /** The kubelet's reason (`CrashLoopBackOff`). */
  reason?: string
  /** What the reason means, when the server knows it. */
  cause?: ReasonWord
  /** Job or CronJob: a run that ends with an error failed, rather than crashed. */
  task?: boolean
  ready?: number
  desired?: number
  pod?: PodFacts
  /** Ready, but no container has a readiness probe: started, not shown to answer. */
  unchecked?: boolean
}

export interface PodFacts {
  /** Ready now, though the reason says it crashed recently. */
  running: boolean
  restarts: number
  lastExit?: { code: number; finished?: string }
}

/** The containers of a replica that have logs: those it runs, then those that ran before them.
 * `named` stands in for a replica that does not list its own. */
export const logContainers = (pod: Pod, named: string[]): string[] => [
  ...new Set([
    ...(pod.containers.length > 0 ? pod.containers : named),
    ...(pod.containerStatuses ?? []).flatMap((c) => (c.init ? [c.name] : [])),
  ]),
]

/** When one of the containers last stopped for its memory, if that was its latest stop: its
 * current run's when that has ended, else its previous run's. */
export function outOfMemory(
  statuses: readonly Schemas.ContainerStatusSummary[],
): { at?: string } | undefined {
  const [latest] = statuses
    .map((c) => c.terminated ?? c.lastTermination)
    .filter((stop) => stop?.outOfMemory)
    .toSorted((a, b) => (b?.finishedAt ?? "").localeCompare(a?.finishedAt ?? ""))
  return latest ? { at: latest.finishedAt ?? undefined } : undefined
}

/** The latest end of a container's earlier run: what the pod last restarted for. */
export function lastStop(
  pod: Pod,
): { container: string; code: number; outOfMemory: boolean; finished?: string } | undefined {
  const last = (pod.containerStatuses ?? [])
    .flatMap((c) => (c.lastTermination ? [{ ...c.lastTermination, container: c.name }] : []))
    .toSorted((a, b) => (b.finishedAt ?? "").localeCompare(a.finishedAt ?? ""))[0]
  return last
    ? {
        container: last.container,
        code: last.exitCode,
        outOfMemory: last.outOfMemory === true,
        finished: last.finishedAt ?? undefined,
      }
    : undefined
}

/** Whether a container of the pod runs now, so a terminal can open in it. */
export const podRuns = (pod: Pod): boolean =>
  pod.ready ||
  (pod.phase === "Running" &&
    (pod.containerStatuses ?? []).some((c) => !c.init && !c.waiting && !c.terminated))

/** A replica's name without its service's: what differs between the rows of one service. */
export function shortPodName(service: { kind: string }, pod: Pick<Pod, "name">): string {
  const generated = service.kind === "Deployment" || service.kind === "DaemonSet"
  return (generated ? pod.name.split("-").at(-1) : undefined) ?? pod.name
}

export type ReasonWord = Schemas.PodCause

export const isTask = (kind: string) => kind === "Job" || kind === "CronJob"

/** Whether a pod runs, how often it restarted and how its last failed run ended. */
function podFacts(pod: Pod): PodFacts {
  const ended = (pod.containerStatuses ?? [])
    .map((c) => c.lastTermination)
    .filter((t): t is NonNullable<typeof t> => !!t && t.exitCode !== 0)
    .toSorted((a, b) => (b.finishedAt ?? "").localeCompare(a.finishedAt ?? ""))[0]
  return {
    running: pod.ready && pod.phase === "Running",
    restarts: pod.restarts,
    lastExit: ended ? { code: ended.exitCode, finished: ended.finishedAt ?? undefined } : undefined,
  }
}

/** Mirrors `crates/zeabur-graph/src/health.rs`; a CronJob between runs has no replica counts. */
export function statusOf(service: Service): Status {
  const { health, word, reason, cause } = service.status
  const counts =
    word === "scheduled"
      ? {}
      : { ready: service.replicas?.ready, desired: service.replicas?.desired }
  const pod = health === "fail" || health === "warn" ? worstPod(service) : undefined
  return {
    health,
    word,
    reason: reason ?? undefined,
    cause: cause ?? undefined,
    task: isTask(service.kind),
    ...counts,
    ...(pod ? { pod: podFacts(pod) } : {}),
    ...(word === "ready" && !hasReadinessCheck(service) ? { unchecked: true } : {}),
  }
}

/** Whether a long-running service's readiness is checked by a probe; a task's always counts. */
function hasReadinessCheck(service: Service): boolean {
  if (isTask(service.kind)) return true
  const main = service.containers.filter((c) => !c.init)
  return main.length === 0 || main.some((c) => !!c.probes?.readiness)
}

export const isHealthy = (status: Status) => status.health === "ok" || status.health === "idle"
export const needsAttention = (status: Pick<Status, "health">) =>
  status.health === "fail" || status.health === "warn"

export const healthRank: Record<Health, number> = { fail: 0, warn: 1, progress: 2, ok: 3, idle: 4 }

export interface Domain {
  host: string
  ingress: string
  /** Listed in the Ingress's TLS section; says nothing of the certificate's validity. Unknown
   * for an HTTPRoute, as the Gateway's listener decides. */
  https?: boolean
  service: Service
}

export interface PublicRoute {
  /** Absent for the default backend or a rule without a host. */
  host?: string
  path?: string
  pathType?: string
  ingress: string
  backend: string
  port?: string
  /** Unknown for an HTTPRoute, as the Gateway's listener decides. */
  https?: boolean
}

export function publicRoutesOf(network: Network, service: Service): PublicRoute[] {
  const mine = new Set(service.endpointNames)
  return routesOf(network, service).flatMap((route) =>
    route.rules
      .filter((rule) => mine.has(rule.service))
      .map((rule) => ({
        host: rule.host ?? undefined,
        path: rule.path ?? undefined,
        pathType: rule.pathType ?? undefined,
        ingress: route.name,
        backend: rule.service,
        port: rule.port ?? undefined,
        https:
          route.origin.kind === "HTTPRoute"
            ? undefined
            : rule.host
              ? (route.tlsHosts?.includes(rule.host) ?? false)
              : false,
      })),
  )
}

export function domainsOf(network: Network, service: Service): Domain[] {
  const seen = new Map<string, Domain>()
  for (const route of publicRoutesOf(network, service))
    if (route.host && !seen.has(route.host))
      seen.set(route.host, {
        host: route.host,
        ingress: route.ingress,
        https: route.https,
        service,
      })
  return [...seen.values()]
}

/** Its domains in the order to open them: a redirect shows another one, a wildcard opens nothing. */
export function sitesOf(network: Network, service: Service): Domain[] {
  const redirects = new Set(
    routesOf(network, service).flatMap((route) => (route.redirects ?? []).map(({ host }) => host)),
  )
  const rank = ({ host }: Domain) => (host.includes("*") ? 2 : redirects.has(host) ? 1 : 0)
  return domainsOf(network, service).toSorted((a, b) => rank(a) - rank(b))
}

export const hostUrl = (domain: Pick<Domain, "host" | "https">) =>
  `${domain.https === false ? "http" : "https"}://${domain.host}`

/** The Secrets a service's variables read with `env` or `envFrom`; mounted ones are files. */
export function envSecretsOf(service: Service): string[] {
  const names = new Set<string>()
  for (const container of service.containers)
    for (const { source } of [...container.env, ...container.importedEnv])
      if (source.kind === "Secret" && source.name) names.add(source.name)
  return [...names]
}

export type Project = Schemas.Project

/** The project's config files and secrets that a service can read variables from. */
export const variableSourcesOf = (resources: Schemas.Resource[]): Schemas.Resource[] =>
  resources.filter(
    (r) =>
      (r.kind === "ConfigMap" || r.kind === "Secret") && !r.name.startsWith("sh.helm.release."),
  )

/** The domains of every service in the project. */
export const projectDomains = (project: Project): Domain[] =>
  project.services.flatMap((service) => domainsOf(project, service))

export interface Claim {
  name: string
  size?: string | null
  sizeBytes?: number | null
  status?: string | null
  storageClass?: string | null
  services: Service[]
  orphan: boolean
}

export function claimsOf(project: Pick<Project, "services" | "resources">): Claim[] {
  const claims = new Map<string, Claim>()
  for (const service of project.services)
    for (const mount of volumesOf(service)) {
      const name = claimOf(mount)
      const claim = claims.get(name) ?? {
        name,
        size: mount.size,
        sizeBytes: mount.sizeBytes,
        status: mount.status,
        storageClass: mount.storageClass,
        services: [],
        orphan: false,
      }
      claim.services.push(service)
      claims.set(name, claim)
    }
  for (const resource of project.resources)
    if (resource.kind === "PersistentVolumeClaim" && !claims.has(resource.name))
      claims.set(resource.name, {
        name: resource.name,
        services: [],
        orphan: resource.attribution.ownership === "orphan",
      })
  return [...claims.values()].toSorted((a, b) => a.name.localeCompare(b.name))
}

export const newestFirst = (a: Event, b: Event) =>
  (b.lastSeenAt ?? "").localeCompare(a.lastSeenAt ?? "")

/** `objects` as events name what they are about. */
export const asRegarding = (kind: string, objects: readonly { name: string }[]) =>
  objects.map(({ name }) => `${kind}/${name}`)

/** What the events of a service are about: the workload itself and its pods. */
export const eventObjects = (service: Service): string[] => [
  `${service.kind}/${service.name}`,
  ...asRegarding("Pod", service.pods),
]

export const isWarning = (event: Event) => event.type === "Warning"
