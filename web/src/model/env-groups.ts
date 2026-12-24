import type { Schemas } from "@/api/client"
import type { EnvRow, KeyRef } from "@/model/env-edit"
import type { Service } from "@/model/service"

interface Given {
  container: string
  env: Schemas.EnvVar
}

/** The variables read from one ConfigMap or Secret. */
export interface ObjectGroup {
  kind: KeyRef["kind"]
  name: string
  /** Those that read one key and can be edited. */
  rows: EnvRow[]
  /** Those that read one key and belong to a database. */
  given: Given[]
  /** The containers' imports of the whole object. */
  imports: { container: string; imported: Schemas.ImportedEnv }[]
}

const objectOf = ({ kind, name }: Schemas.ValueSource) =>
  (kind === "ConfigMap" || kind === "Secret") && name ? { kind, name } : undefined

/** The variables by where they come from in the cluster: the service itself, each ConfigMap or
 * Secret it reads, and Kubernetes. A row moved here stays in its group until it is saved. */
export function groupVariables(service: Pick<Service, "containers">, rows: readonly EnvRow[]) {
  const edited = new Set(
    rows.flatMap((row) => (row.was ? [`${row.container}/${row.was.name}`] : [])),
  )
  const objects = new Map<string, ObjectGroup>()
  const groupOf = ({ kind, name }: { kind: KeyRef["kind"]; name: string }) => {
    const id = `${kind}/${name}`
    const group = objects.get(id) ?? { kind, name, rows: [], given: [], imports: [] }
    objects.set(id, group)
    return group
  }
  const system: Given[] = []
  for (const { name: container, env, importedEnv } of service.containers) {
    for (const variable of env) {
      if (edited.has(`${container}/${variable.name}`)) continue
      const object = objectOf(variable.source)
      if (object) groupOf(object).given.push({ container, env: variable })
      else system.push({ container, env: variable })
    }
    for (const imported of importedEnv) {
      const object = objectOf(imported.source)
      if (object) groupOf(object).imports.push({ container, imported })
    }
  }
  const own: EnvRow[] = []
  for (const row of rows) {
    if (row.was?.from) groupOf(row.was.from).rows.push(row)
    else own.push(row)
  }
  const sorted = [...objects.values()].toSorted(
    (a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name),
  )
  return { own, objects: sorted, system }
}
