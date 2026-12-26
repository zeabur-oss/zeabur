// A service from a container image: the "Docker image" form, sent as one `createImageService`
// change. The server makes its objects.
import { registryPath } from "@/model/builds"
import { parseDotenv } from "@/model/env-edit"
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { type Profile } from "@/model/pod-security"
import { textProblem } from "@/model/rules"
import { startField, startText, type StartText } from "@/model/start-command"

type Change = Schemas.Change

/** A variable of the new service: a value, or a key of a Secret (a database's connection). */
export type ServiceVariable = Schemas.ServiceVariable

export type ServiceVolume = Schemas.ServiceVolume

export interface ImageService {
  image: string
  name: string
  /** Empty: a worker, which takes no connections. */
  port: string
  publicUrl: boolean
  /** The person chose `publicUrl`; until then it follows the cluster's suffix. */
  publicChosen: boolean
  host: string
  variables: ServiceVariable[]
  /** Plain values go in the Secret `<name>-env` rather than in the Deployment. */
  secretVariables: boolean
  volumes?: ServiceVolume[]
  replicas: number
  /** The private registry's login: typed in, or a Secret of the project. */
  pull?: Pick<Schemas.ImageServiceChange, "registry" | "pullSecret">
  security: Profile
  start: StartText
}

export const newImageService = (): ImageService => ({
  image: "",
  name: "",
  port: "",
  publicUrl: false,
  publicChosen: false,
  host: "",
  variables: [],
  secretVariables: true,
  replicas: 1,
  security: "baseline",
  start: startText(undefined),
})

const NAME = rules["ImageServiceChange.name"]
const IMAGE = new RegExp(rules["ImageServiceChange.image"].pattern)
const COMPONENT = /^[a-z0-9]+(?:(?:[.]|_{1,2}|-+)[a-z0-9]+)*$/
const HOST = /^(?=.{1,253}$)([a-z0-9]([-a-z0-9]{0,61}[a-z0-9])?\.)+[a-z]([-a-z0-9]{0,61}[a-z0-9])?$/
const VARIABLE = /^[A-Za-z_][A-Za-z0-9_]*$/

/** The repository's last path segment, without tag or digest. */
function repository(image: string): string {
  return registryPath(image).path.split("/").at(-1) ?? ""
}

/** Whether the reference pins a tag or a digest; without one the registry serves `latest`. */
export function hasTag(image: string): boolean {
  const value = image.trim()
  return value.includes("@") || (value.split("/").at(-1) ?? "").includes(":")
}

/** A name for the service from its image, as a DNS label, with `-2`, `-3`… past those taken. */
export function nameFromImage(image: string, taken: readonly string[]): string {
  const base =
    repository(image.trim().toLowerCase())
      .replace(/[^a-z0-9-]+/g, "-")
      .replace(/^[^a-z]+/, "")
      .slice(0, NAME.maxLength - 3)
      .replace(/-+$/, "") || "app"
  if (!taken.includes(base)) return base
  for (let n = 2; ; n += 1) if (!taken.includes(`${base}-${n}`)) return `${base}-${n}`
}

export type FieldProblem = "empty" | "invalid" | "long" | "taken"

export function imageProblem(image: string): "empty" | "invalid" | undefined {
  const value = image.trim()
  if (value === "") return "empty"
  if (!IMAGE.test(value)) return "invalid"
  return registryPath(value)
    .path.split("/")
    .every((part) => COMPONENT.test(part))
    ? undefined
    : "invalid"
}

export function serviceNameProblem(
  name: string,
  taken: readonly string[],
): FieldProblem | undefined {
  if (name === "") return "empty"
  const problem = textProblem(name, NAME)
  if (problem) return problem
  return taken.includes(name) ? "taken" : undefined
}

export function portProblem(port: string): "invalid" | undefined {
  if (port.trim() === "") return undefined
  const n = Number(port.trim())
  return Number.isInteger(n) && n >= 1 && n <= 65535 ? undefined : "invalid"
}

/** What is wrong with the port of a service that is, or is not, on the internet: one that is needs
 * a port. */
export const servedPortProblem = (
  port: string,
  publicUrl: boolean,
  variables: readonly ServiceVariable[] = [],
): "missing" | "invalid" | "mismatch" | undefined => {
  if (!port.trim()) return publicUrl ? "missing" : undefined
  if (portProblem(port)) return "invalid"
  if (
    variables.some(
      (v) =>
        v.name === "PORT" &&
        !v.valueFrom &&
        !v.expands &&
        (!/^\+?\d+$/.test(v.value ?? "") || Number(v.value) !== Number(port)),
    )
  )
    return "mismatch"
  return undefined
}

export function hostProblem(host: string): "empty" | "invalid" | undefined {
  const value = host.trim()
  if (value === "") return "empty"
  return HOST.test(value) ? undefined : "invalid"
}

/** `<service>-<project>.<suffix>`, or nothing to suggest without a suffix. */
export const suggestedHost = (service: string, project: string, suffix?: string | null) =>
  suffix && service ? `${service}-${project}.${suffix}` : ""

/** What Add domain starts with for an existing service: its `suggestedHost` under the first
 * suffix, unless one of `taken` already is. */
export function generatedHost(
  service: string,
  project: string,
  suffixes: readonly string[] | null | undefined,
  taken: readonly (string | null | undefined)[],
) {
  const host = suggestedHost(service, project, suffixes?.[0])
  return taken.includes(host) ? "" : host
}

/** The name a built service gets before the person types one: from the repository or folder,
 * else `web`. */
export const builtName = (source: string, taken: readonly string[]) =>
  nameFromImage(source || "web", taken)

/** What the host field shows while it is empty: the shape `suggestedHost` gives. */
export const hostPlaceholder = (project: string, suffix?: string | null) =>
  suffix ? `<name>-${project}.${suffix}` : "web.example.com"

/** The variables of `.env` text, the last one of a name kept, and the lines that are none. */
export function envVariables(text: string): { variables: Schemas.NameValue[]; bad: number[] } {
  const { entries, unread } = parseDotenv(text)
  const named = entries.filter((e) => VARIABLE.test(e.name))
  const unnamed = entries.filter((e) => !VARIABLE.test(e.name))
  return {
    variables: named
      .filter((e, i) => !named.slice(i + 1).some((later) => later.name === e.name))
      .map(({ name, value }) => ({ name, value })),
    bad: [...unread, ...unnamed.map((e) => e.line)].toSorted((a, b) => a - b),
  }
}

/** The change the form sends. */
export function imageChange(form: ImageService): Schemas.ImageServiceChange {
  const port = form.port.trim() === "" ? undefined : Number(form.port)
  return {
    name: form.name,
    image: form.image.trim(),
    ...(port ? { port } : {}),
    ...(port && form.publicUrl ? { host: form.host.trim() } : {}),
    variables: form.variables,
    secretVariables: form.secretVariables,
    volumes: form.volumes ?? [],
    replicas: form.replicas,
    ...form.pull,
    ...startField(form.start),
    security: form.security,
  }
}

export const createImageService = (form: ImageService): Change[] => [
  { op: "createImageService", ...imageChange(form) },
]

/** What a person may create, by kind, as the creatable list hints; absent kinds are unknown. */
export type Rights = (group: string, resource: string) => Schemas.AccessReview

export function rightsOf(
  list: { items: Pick<Schemas.CreatableKind, "group" | "resource" | "access">[] } | undefined,
): Rights {
  return (group, resource) =>
    list?.items.find((k) => k.group === group && k.resource === resource)?.access ?? {
      allowed: false,
    }
}

/** Which parts of the form the person's rights allow; `denied` hides, `unknown` offers. */
export function imageOptions(rights: Rights) {
  const may = (group: string, resource: string) => !rights(group, resource).denied
  return {
    deploy: may("apps", "deployments"),
    port: may("", "services"),
    publicUrl: may("", "services") && may("networking.k8s.io", "ingresses"),
    secrets: may("", "secrets"),
    volume: may("", "persistentvolumeclaims"),
  }
}

/** Whether the service gets a public address. On by default when the cluster has a suffix to
 * fill the host from, as for Git and uploads, until the person chooses. */
export function publishChoice(
  chosen: boolean,
  on: boolean,
  suffixes?: readonly string[] | null,
): boolean {
  return chosen ? on : Boolean(suffixes?.[0])
}
