import { parse } from "yaml"
import * as z from "zod/mini"

import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries"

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

export function imageVersion(image: string) {
  const [name = ""] = image.split("@")
  const colon = name.lastIndexOf(":")
  const tagged = colon > name.lastIndexOf("/")
  return {
    repository: tagged ? name.slice(0, colon) : name,
    version: tagged ? name.slice(colon + 1) : "latest",
    pinned: image.includes("@"),
  }
}

export function withVersion(original: string, value: string) {
  const { repository, version } = imageVersion(original)
  if (value === version) return original
  return `${repository}:${value}`
}

export function registrySecrets(items: Schemas.SecretKeys[]) {
  return items
    .filter(({ keys }) => keys.includes(".dockerconfigjson") || keys.includes(".dockercfg"))
    .map((s) => s.name)
}

export function createLogin(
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
        ".dockerconfigjson": JSON.stringify({ auths: { [server]: { username, password, auth } } }),
      },
    },
  }
}

export function imageChanges(
  workload: Schemas.WorkloadRef,
  { name, ...resource }: ObjectAddress,
  before: Images,
  after: Images,
): Schemas.Change[] {
  const changes: Schemas.Change[] = []
  // A spec edit merges into the fetched object. Do it before per-container patches
  // so it cannot undo an image change in the planner's working copy.
  if (before.secrets.join(",") !== after.secrets.join(",")) {
    const imagePullSecrets = after.secrets.length ? after.secrets.map((name) => ({ name })) : null
    const spec = { template: { spec: { imagePullSecrets } } }
    changes.push({
      op: "edit",
      name,
      resource,
      specOnly: true,
      yaml: JSON.stringify({
        spec: workload.kind === "CronJob" ? { jobTemplate: { spec } } : spec,
      }),
    })
  }
  for (const { name: container, image } of after.containers) {
    if (before.containers.find((c) => c.name === container)?.image !== image) {
      changes.push({ op: "image", workload, container, image })
    }
  }
  return changes
}
