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

type Object = Pick<ObjectGroup, "kind" | "name">

/** The groups of objects, made as they are asked for. */
function objectGroups() {
  const groups = new Map<string, ObjectGroup>()
  const of = ({ kind, name }: Object) => {
    const id = `${kind}/${name}`
    const group = groups.get(id) ?? { kind, name, rows: [], given: [], imports: [] }
    groups.set(id, group)
    return group
  }
  const sorted = () =>
    [...groups.values()].toSorted(
      (a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name),
    )
  return { of, sorted }
}

/** The variables by where they come from in the cluster: the service itself, each ConfigMap or
 * Secret it reads, and Kubernetes. A row moved here stays in its group until it is saved. */
export function groupVariables(
  { containers }: Pick<Service, "containers">,
  rows: readonly EnvRow[],
) {
  const edited = new Set(rows.map((row) => `${row.container}/${row.was?.name}`))
  const given = containers.flatMap((c) =>
    c.env
      .filter((env) => !edited.has(`${c.name}/${env.name}`))
      .map((env) => ({ container: c.name, env })),
  )
  const groups = objectGroups()
  for (const item of given) {
    const object = objectOf(item.env.source)
    if (object) groups.of(object).given.push(item)
  }
  for (const { name: container, importedEnv } of containers)
    for (const imported of importedEnv) {
      const object = objectOf(imported.source)
      if (object) groups.of(object).imports.push({ container, imported })
    }
  for (const row of rows) if (row.was?.from) groups.of(row.was.from).rows.push(row)
  return {
    own: rows.filter((row) => !row.was?.from),
    objects: groups.sorted(),
    system: given.filter(({ env }) => !objectOf(env.source)),
  }
}

/** What the filter leaves of an object's variables. The object's name matches all of them, and the
 * open editor stays. */
export function filterGroup(
  { kind, name, rows, given, imports }: ObjectGroup,
  {
    matches,
    keysOf,
    valueOf,
    openId,
  }: {
    matches: (...words: (string | null | undefined)[]) => boolean
    /** Undefined while the object's keys are not read. */
    keysOf: (imported: Schemas.ImportedEnv) => { name: string; value?: string }[] | undefined
    valueOf: (ref: KeyRef) => string | undefined
    openId?: string
  },
) {
  const read = (key?: string | null) => (key ? valueOf({ kind, name, key }) : undefined)
  return {
    items: [
      ...rows.filter((row) => row.id === openId || matches(row.name, row.value, name)),
      ...given.filter(({ env }) => matches(env.name, name, read(env.source.key))),
    ],
    imports: imports.filter(
      ({ imported }) =>
        matches(imported.prefix, name) ||
        keysOf(imported)?.some((entry) => matches(entry.name, entry.value)),
    ),
  }
}
