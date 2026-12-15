// Where the editor's variables live: in `env`, or in a Secret or ConfigMap key that `env`
// references. A value moves into a Secret key and back without changing its place in `env`.
import type { Schemas } from "@/api/client"
import { sameRef, type EnvRow, type KeyRef } from "@/model/env-edit"

/** The key an `env` entry references, when it is a Secret's or ConfigMap's. */
export function keyRefOf(env: Schemas.EnvVar): KeyRef | undefined {
  const { kind, name, key } = env.source
  return (kind === "Secret" || kind === "ConfigMap") && name && key
    ? { kind, name, key }
    : undefined
}

/** The changes that write `edits`: into each object that exists, or a new Secret made with
 * them. */
export function keyChanges(
  edits: readonly { kind: KeyRef["kind"]; name: string; changes: Schemas.DataEdit[] }[],
  exists: (kind: KeyRef["kind"], name: string) => boolean,
): Schemas.Change[] {
  return edits.map(({ kind, name, changes }): Schemas.Change => {
    if (exists(kind, name)) return { op: "data", kind, name, changes }
    const values = Object.fromEntries(changes.map((edit) => [edit.key, edit.value ?? ""]))
    return {
      op: "create",
      object:
        kind === "Secret"
          ? { apiVersion: "v1", kind, metadata: { name }, type: "Opaque", stringData: values }
          : { apiVersion: "v1", kind, metadata: { name }, data: values },
    }
  })
}

/** The editor's rows: the containers' `env` entries that hold a value or read a key, in order,
 * with the `env` changes the draft already holds for the workload applied. */
export function startRows({
  entries,
  staged,
  workload,
  fallback,
  newRow,
}: {
  entries: { container: string; env: Schemas.EnvVar }[]
  staged: readonly Schemas.Change[]
  workload: Schemas.WorkloadRef
  fallback: string
  newRow: (container: string) => EnvRow
}): EnvRow[] {
  let rows = entries.map(({ container, env }) => rowOf(container, env))
  for (const change of staged)
    if (
      change.op === "env" &&
      change.workload.kind === workload.kind &&
      change.workload.name === workload.name
    )
      for (const edit of change.changes)
        rows = withEnvEdit(rows, change.container ?? fallback, edit, newRow)
  return rows
}

function rowOf(container: string, env: Schemas.EnvVar): EnvRow {
  const from = keyRefOf(env)
  const value = from ? "" : (env.value ?? "")
  return {
    id: `${container}/${env.name}`,
    container,
    name: env.name,
    value,
    was: { name: env.name, value: from ? undefined : value, from },
    removed: false,
    from,
  }
}

function withEnvEdit(
  rows: EnvRow[],
  container: string,
  edit: Schemas.EnvEdit,
  newRow: (container: string) => EnvRow,
): EnvRow[] {
  const at = (row: EnvRow) => row.container === container && row.was?.name === edit.name
  const from = refOfEdit(edit)
  const set = { from, value: from ? "" : (edit.value ?? ""), moved: false }
  if (!rows.some(at))
    return edit.op === "remove"
      ? rows
      : [...rows, { ...newRow(container), name: edit.name, ...set }]
  return rows.map((row) =>
    !at(row) ? row : edit.op === "remove" ? { ...row, removed: true } : { ...row, ...set },
  )
}

function refOfEdit(edit: Schemas.EnvEdit): KeyRef | undefined {
  const from = edit.valueFrom
  if (!from?.key) return undefined
  if (from.secretName) return { kind: "Secret", name: from.secretName, key: from.key }
  if (from.configMapName) return { kind: "ConfigMap", name: from.configMapName, key: from.key }
  return undefined
}

/** An RFC 1123 subdomain, as kube-apiserver checks a Secret's name. */
export const secretName = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$/
/** A Secret or ConfigMap key. */
const keyName = /^[-._a-zA-Z0-9]+$/

/** Whether Kubernetes reads `value` differently in `env` and in a Secret: it expands `$(NAME)`
 * and turns `$$` into `$` only in a plain `env` value, so such a value can't move either way. */
export const expands = (value: string) => /\$[($]/.test(value)

/** The key a variable moves into, or what is wrong with the target. A key in `taken`, which
 * another variable reads or another edit writes, is refused, and so is a key the Secret already
 * holds, so a move writes only a key that has no value yet. An existing Secret's keys must be
 * read first: until then `held` is undefined and the move waits. */
export function moveTarget({
  name,
  key,
  secrets,
  isNew,
  held,
  taken = [],
}: {
  name: string
  key: string
  /** The project's Secrets. */
  secrets: readonly string[]
  isNew: boolean
  /** The keys the chosen existing Secret holds, once read. */
  held?: readonly string[]
  taken?: readonly KeyRef[]
}) {
  const target: KeyRef = { kind: "Secret", name: name.trim(), key }
  const badName = isNew && !secretName.test(target.name)
  const nameTaken = isNew && secrets.includes(target.name)
  const badKey = !keyName.test(key)
  const unread = !isNew && held === undefined
  const keyTaken = taken.some((ref) => sameRef(ref, target)) || (held ?? []).includes(key)
  const ok = !badName && !nameTaken && !badKey && !unread && !keyTaken
  return { ref: ok ? target : undefined, badName, nameTaken, badKey, unread, keyTaken }
}

/** `rows` with the row of `id` moved into `from`, or back into `env` when `from` is not given.
 * A row moves back with the value its key holds, `valueOf` it, or the value it was moving. */
export const moveRow = (
  rows: readonly EnvRow[],
  id: string,
  from: KeyRef | undefined,
  valueOf: (ref: KeyRef) => string | undefined,
): EnvRow[] =>
  rows.map((row) => {
    if (row.id !== id) return row
    if (from) return { ...row, from, moved: true }
    const value = row.from && !row.moved ? (valueOf(row.from) ?? "") : row.value
    return { ...row, from: undefined, moved: false, value }
  })

/** The keys a move must not write, besides those its Secret already holds: those the rows read
 * and those a staged change writes. */
export function takenKeysOf({
  rows,
  draft,
}: {
  rows: readonly EnvRow[]
  /** The draft, whose staged changes write keys. */
  draft: { changes: readonly Schemas.Change[] } | null
}): KeyRef[] {
  return [
    ...rows.flatMap((row) => (row.from && !row.removed ? [row.from] : [])),
    ...(draft?.changes ?? []).flatMap((change) =>
      change.op === "data" && (change.kind === "Secret" || change.kind === "ConfigMap")
        ? change.changes.map((edit): KeyRef => ({
            kind: change.kind as KeyRef["kind"],
            name: change.name,
            key: edit.key,
          }))
        : [],
    ),
  ]
}

/** What a row's value is: the value of the key it reads, when known, or the value it holds. */
export const rowValue = (row: EnvRow, valueOf: (ref: KeyRef) => string | undefined) =>
  row.from && !row.moved ? valueOf(row.from) : row.value

/** All names are needed to decide between creating and editing a ConfigMap.
 * Only expose values for variable sources in use or selected in the editor. */
export function variableConfigMaps(
  items: readonly { origin: { name: string }; data: Record<string, string> }[],
  sources: readonly ({ kind: string; name?: string | null } | undefined)[],
) {
  const selected = new Set(sources.filter((s) => s?.kind === "ConfigMap").map((s) => s?.name))
  const names = new Set<string>()
  const values = new Map<string, Record<string, string>>()
  for (const { origin, data } of items) {
    names.add(origin.name)
    if (selected.has(origin.name)) values.set(origin.name, data)
  }
  return { names, values }
}
