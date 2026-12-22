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

export function secretNames(text: string) {
  if (!text.trim()) return []
  const names = text.split(",").map((name) => name.trim())
  const label = /^[a-z0-9](?:[-a-z0-9]*[a-z0-9])?$/
  if (
    new Set(names).size !== names.length ||
    names.some((name) => name.length > 253 || !name.split(".").every((part) => label.test(part)))
  )
    return undefined
  return names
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
