import type { Schemas } from "@/api/client"
import { isVariableName, type Parsed } from "@/model/env-edit"

/** The Secret a service keeps its own secret variables in, as "Deploy an image" names it. */
export const ownSecret = (service: string) => `${service}-env`

export interface SecretVariables {
  workload: Schemas.WorkloadRef
  container: string
  /** The service's Secret is in the project. */
  exists: boolean
  /** The container reads every key of it already (`envFrom`). */
  imported: boolean
  values: Record<string, string>
}

/** Sets the keys in the service's Secret, made first when missing, and has the container read
 * every key of it. */
export function secretVariableChanges(form: SecretVariables): Schemas.Change[] {
  const name = ownSecret(form.workload.name)
  const write: Schemas.Change = form.exists
    ? {
        op: "data",
        kind: "Secret",
        name,
        changes: Object.entries(form.values).map(([key, value]) => ({ op: "set", key, value })),
      }
    : {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name, labels: { "app.kubernetes.io/name": form.workload.name } },
          type: "Opaque",
          stringData: form.values,
        },
      }
  const read: Schemas.Change[] = form.imported
    ? []
    : [
        {
          op: "envImport",
          workload: form.workload,
          container: form.container,
          kind: "Secret",
          name,
        },
      ]
  return [write, ...read]
}

export type SecretVariablesProblem =
  | { kind: "empty" }
  | { kind: "unread"; line: number }
  | { kind: "invalid"; name: string }
  | { kind: "taken"; name: string }
  | { kind: "prefixed"; prefix: string }

/** Why the lines cannot be added to a container that already has the variables `taken`. A
 * container that reads the Secret with `prefix` would see other names than the lines give. */
export function secretVariablesProblem(
  parsed: Parsed,
  taken: ReadonlySet<string>,
  prefix?: string,
): SecretVariablesProblem | undefined {
  if (prefix) return { kind: "prefixed", prefix }
  const unread = parsed.unread[0]
  if (parsed.entries.length === 0) return { kind: "empty" }
  if (unread !== undefined) return { kind: "unread", line: unread }
  const invalid = parsed.entries.find((e) => !isVariableName(e.name))
  if (invalid) return { kind: "invalid", name: invalid.name }
  const clash = parsed.entries.find((e) => taken.has(e.name))
  return clash ? { kind: "taken", name: clash.name } : undefined
}
