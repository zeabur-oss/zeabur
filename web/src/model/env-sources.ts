// Where the editor's variables live: in `env`, or in a Secret or ConfigMap key that `env`
// references. The editor moves a variable between the two without changing its place in `env`.
import type { Schemas } from "@/api/client"
import { sameRef, type EnvRow, type keyEditsOf, type KeyRef } from "@/model/env-edit"

/** The key an `env` entry references, when it is a Secret's or ConfigMap's. */
export function keyRefOf(env: Schemas.EnvVar): KeyRef | undefined {
  const { kind, name, key } = env.source
  return (kind === "Secret" || kind === "ConfigMap") && name && key
    ? { kind, name, key }
    : undefined
}

/** `rows` once a Secret's values are read: each row that reads one of its keys shows the value. */
export const withRevealed = (
  rows: readonly EnvRow[],
  secret: string,
  revealed: Readonly<Record<string, { value: string }>>,
): EnvRow[] =>
  rows.map((row) => {
    const from = row.from
    const value =
      row.hidden && from?.kind === "Secret" && from.name === secret
        ? revealed[from.key]?.value
        : undefined
    if (value === undefined) return row
    const was = row.was && sameRef(row.was.from, from) ? { ...row.was, value } : row.was
    return { ...row, value, hidden: false, was, stored: storedOf(from, value) }
  })

/** `rows` once a Secret is hidden again, or every Secret when `secret` is not given: each row
 * that reads one of its keys and still holds the stored value shows dots. */
export const withHidden = (rows: readonly EnvRow[], secret?: string): EnvRow[] =>
  rows.map((row) =>
    readsSecret(row, secret) && showsStored(row) ? { ...row, value: "", hidden: true } : row,
  )

const readsSecret = (row: EnvRow, secret?: string) =>
  row.from?.kind === "Secret" && (secret === undefined || row.from.name === secret)

const showsStored = (row: EnvRow) =>
  !row.hidden && sameRef(row.was?.from, row.from) && row.value === row.was?.value

/** `rows` with `next` in place of the row of its id. A key holds one value, so every other row
 * that reads the same key takes its value. */
export const changeRow = (rows: readonly EnvRow[], next: EnvRow): EnvRow[] =>
  rows.map((row) =>
    row.id === next.id
      ? next
      : next.from && !next.removed && !row.removed && sameRef(row.from, next.from)
        ? { ...row, value: next.value, hidden: next.hidden }
        : row,
  )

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

/** `kind/name/key` of each key the editor writes, the keys it stands in for in the draft. Edits
 * staged elsewhere to the other keys its rows read are kept. */
export const keysOf = (edits: ReturnType<typeof keyEditsOf>) =>
  edits.flatMap(({ kind, name, changes }) => changes.map(({ key }) => refId({ kind, name, key })))

const refId = (ref: KeyRef) => `${ref.kind}/${ref.name}/${ref.key}`

type ValueOf = (ref: KeyRef) => string | undefined

/** The editor's rows: the containers' `env` entries that hold a value or read a key, in order,
 * with the changes the draft already holds for them applied. */
export function startRows({
  entries,
  valueOf,
  staged,
  workload,
  fallback,
  newRow,
}: {
  entries: { container: string; env: Schemas.EnvVar }[]
  /** A referenced key's value, when it is known. */
  valueOf: ValueOf
  staged: readonly Schemas.Change[]
  workload: Schemas.WorkloadRef
  fallback: string
  newRow: (container: string) => EnvRow
}): EnvRow[] {
  let rows = entries.map(({ container, env }) => rowOf(container, env, valueOf))
  for (const change of staged) {
    if (change.op === "data") rows = withData(rows, change)
    else if (
      change.op === "env" &&
      change.workload.kind === workload.kind &&
      change.workload.name === workload.name
    )
      for (const edit of change.changes)
        rows = withEnvEdit(rows, change.container ?? fallback, edit, valueOf, newRow)
  }
  return rows
}

function rowOf(container: string, env: Schemas.EnvVar, valueOf: ValueOf): EnvRow {
  const from = keyRefOf(env)
  const value = from ? valueOf(from) : (env.value ?? "")
  return {
    id: `${container}/${env.name}`,
    container,
    name: env.name,
    value: value ?? "",
    was: value === undefined ? { name: env.name, from } : { name: env.name, value, from },
    removed: false,
    from,
    hidden: value === undefined,
    stored: storedOf(from, value),
  }
}

const storedOf = (from: KeyRef | undefined, value: string | undefined) =>
  from && value !== undefined ? { from, value } : undefined

function withEnvEdit(
  rows: EnvRow[],
  container: string,
  edit: Schemas.EnvEdit,
  valueOf: ValueOf,
  newRow: (container: string) => EnvRow,
): EnvRow[] {
  const at = (row: EnvRow) => row.container === container && row.was?.name === edit.name
  const from = refOfEdit(edit)
  const value = from ? valueOf(from) : (edit.value ?? "")
  const set = {
    from,
    value: value ?? "",
    hidden: value === undefined,
    stored: storedOf(from, value),
  }
  if (!rows.some(at))
    return edit.op === "remove"
      ? rows
      : [...rows, { ...newRow(container), name: edit.name, ...set }]
  return rows.map((row) =>
    !at(row) ? row : edit.op === "remove" ? { ...row, removed: true } : { ...row, ...set },
  )
}

function withData(rows: EnvRow[], change: Extract<Schemas.Change, { op: "data" }>): EnvRow[] {
  const set = new Map(
    change.changes.flatMap((edit) => (edit.op === "set" ? [[edit.key, edit.value ?? ""]] : [])),
  )
  return rows.map((row) => {
    const value =
      row.from?.kind === change.kind && row.from.name === change.name
        ? set.get(row.from.key)
        : undefined
    return value === undefined ? row : { ...row, value, hidden: false }
  })
}

function refOfEdit(edit: Schemas.EnvEdit): KeyRef | undefined {
  const from = edit.valueFrom
  if (!from?.key) return undefined
  if (from.secretName) return { kind: "Secret", name: from.secretName, key: from.key }
  if (from.configMapName) return { kind: "ConfigMap", name: from.configMapName, key: from.key }
  return undefined
}

/** An RFC 1123 subdomain, as kube-apiserver checks a Secret's name. */
const secretName = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$/
/** A Secret or ConfigMap key. */
const keyName = /^[-._a-zA-Z0-9]+$/

/** The key a variable moves into, or what is wrong with the name of a new Secret or the key. */
export function moveTarget(name: string, key: string, isNew: boolean) {
  const badName = isNew && !secretName.test(name.trim())
  const badKey = !keyName.test(key)
  const ref: KeyRef | undefined =
    badName || badKey ? undefined : { kind: "Secret", name: name.trim(), key }
  return { ref, badName, badKey }
}
