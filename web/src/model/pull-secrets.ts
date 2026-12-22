// The edit that sets a workload's `imagePullSecrets`, and what a review reads back from it.
import * as z from "zod/mini"

const pod = z.object({
  template: z.object({
    spec: z.object({ imagePullSecrets: z.nullable(z.array(z.object({ name: z.string() }))) }),
  }),
})
const edit = z.object({
  spec: z.union([pod, z.object({ jobTemplate: z.object({ spec: pod }) })]),
})

/** The partial object, as an `edit` change with `specOnly` takes it. */
export function pullSecretsYaml(kind: string, names: readonly string[]): string {
  const imagePullSecrets = names.length > 0 ? names.map((name) => ({ name })) : null
  const spec = { template: { spec: { imagePullSecrets } } }
  return JSON.stringify({ spec: kind === "CronJob" ? { jobTemplate: { spec } } : spec })
}

/** The names such an edit sets; undefined for any other edit. */
export function pullSecretsOf(yaml: string): string[] | undefined {
  let value: unknown
  try {
    value = JSON.parse(yaml)
  } catch {
    return undefined
  }
  const { data } = z.safeParse(edit, value)
  if (!data) return undefined
  const { template } = "jobTemplate" in data.spec ? data.spec.jobTemplate.spec : data.spec
  return (template.spec.imagePullSecrets ?? []).map((s) => s.name)
}
