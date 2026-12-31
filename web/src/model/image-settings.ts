import { parse } from "yaml"
import * as z from "zod/mini"

import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries"
import { pullSecretsYaml } from "@/model/pull-secrets"

const template = z.object({
  template: z.object({
    spec: z.object({
      containers: z.array(z.object({ name: z.string(), image: z.string() })).check(z.minLength(1)),
      imagePullSecrets: z.optional(z.array(z.object({ name: z.string() }))),
    }),
  }),
})
const scheduled = z.object({ jobTemplate: z.object({ spec: template }) })

export function imageSettings(yaml: string, kind: string) {
  try {
    const { spec } = parse(yaml) as { spec: unknown }
    const job = kind === "CronJob" ? scheduled.parse(spec).jobTemplate.spec : template.parse(spec)
    const pod = job.template.spec
    return {
      containers: pod.containers,
      secrets: (pod.imagePullSecrets ?? []).map((s) => s.name),
    }
  } catch {
    return undefined
  }
}

export type Images = NonNullable<ReturnType<typeof imageSettings>>

/** Where the tag (and digest) of a reference starts: its end when it names none. */
export function tagStart(image: string): number {
  const at = image.indexOf("@")
  const name = at < 0 ? image : image.slice(0, at)
  const colon = name.lastIndexOf(":")
  if (colon > name.lastIndexOf("/")) return colon + 1
  return at < 0 ? image.length : at
}

/** A reference in two parts: the image, and its tag with or without a digest, or its digest alone. */
export function splitImage(image: string): { name: string; version: string } {
  const start = tagStart(image)
  const version = image.slice(start).replace(/^@/, "")
  return { name: image.slice(0, start).replace(/:$/, ""), version }
}

/** The reference of an image and a version. An image typed with its own tag keeps that one. */
export function joinImage(name: string, version: string): string {
  if (name === "" || version === "" || tagStart(name) < name.length) return name
  return `${name}${/^[a-z0-9]+:[0-9a-f]{32,}$/i.test(version) ? "@" : ":"}${version}`
}

/** The registry's host as a login names it. */
export function registryOf(image: string) {
  const host = image.trim().toLowerCase().split("/")[0] ?? ""
  if (!image.includes("/") || host === "index.docker.io") return "docker.io"
  return host.includes(".") || host.includes(":") || host === "localhost" ? host : "docker.io"
}

/** The project's Secrets that hold registry logins. */
export function registrySecrets(items: readonly Schemas.SecretKeys[]) {
  return items
    .filter(({ keys }) => keys.includes(".dockerconfigjson") || keys.includes(".dockercfg"))
    .map((s) => s.name)
}

/** What an image is pulled with: a Secret of the project, or a login typed in. */
export type PullLogin = { secret: string } | Schemas.RegistryLogin

export const newLogin = (server = ""): Schemas.RegistryLogin => ({
  server,
  username: "",
  password: "",
})

export const loginComplete = (login: PullLogin) =>
  "secret" in login || [login.server, login.username, login.password].every((v) => v.trim() !== "")

export const pullOf = (login: PullLogin): Schemas.ImagePull =>
  "secret" in login
    ? { type: "secret", name: login.secret }
    : { type: "login", ...login, server: login.server.trim() }

function createLogin(
  name: string,
  { server, username, password }: Schemas.RegistryLogin,
): Schemas.Change {
  const bytes = new TextEncoder().encode(`${username}:${password}`)
  const auth = btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""))
  return {
    op: "create",
    object: {
      apiVersion: "v1",
      kind: "Secret",
      metadata: { name },
      type: "kubernetes.io/dockerconfigjson",
      stringData: {
        ".dockerconfigjson": JSON.stringify({
          auths: { [server.trim()]: { username, password, auth } },
        }),
      },
    },
  }
}

/** `<service>-registry`, as a new service names it, or the first of `-2`, `-3`… not taken. */
function freeName(base: string, taken: ReadonlySet<string>): string {
  let name = base
  for (let n = 2; taken.has(name); n++) name = `${base}-${n}`
  return name
}

/** The images `typed`, by container, that are still to save once `applied` runs. */
export const typedAfter = (
  typed: Readonly<Record<string, string>>,
  applied: Readonly<Record<string, string>>,
) => Object.fromEntries(Object.entries(typed).filter(([name, image]) => applied[name] !== image))

/** The changes that run `images` (by container) pulled with `logins`. A typed login becomes a new
 * Secret; one no longer listed stays in the project. */
export function imageChanges(
  workload: Schemas.WorkloadRef,
  { name, ...resource }: ObjectAddress,
  before: Images,
  images: Readonly<Record<string, string>>,
  logins: readonly PullLogin[],
  secretNames: readonly string[],
): Schemas.Change[] {
  const changes: Schemas.Change[] = []
  const taken = new Set([...secretNames, ...before.secrets])
  const secrets = logins.map((login) => {
    if ("secret" in login) return login.secret
    const created = freeName(`${workload.name}-registry`, taken)
    taken.add(created)
    changes.push(createLogin(created, login))
    return created
  })
  if (JSON.stringify(before.secrets) !== JSON.stringify(secrets)) {
    changes.push({
      op: "edit",
      name,
      resource,
      specOnly: true,
      yaml: pullSecretsYaml(workload.kind, secrets),
    })
  }
  for (const { name: container, image } of before.containers) {
    const wanted = images[container]
    if (wanted !== undefined && wanted !== image)
      changes.push({ op: "image", workload, container, image: wanted })
  }
  return changes
}
