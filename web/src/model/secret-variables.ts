// The service's own Secret, `<service>-env`, as the Variables editor keeps secret variables in
// it: its keys as rows, and the changes that write them.
import type { Schemas } from "@/api/client"
import type { EnvRow } from "@/model/env-edit"

/** The Secret a service keeps its own secret variables in, as "Deploy an image" names it. */
export const ownSecret = (service: string) => `${service}-env`

/** The Secret's keys as rows of `container`: with their values when revealed, else hidden. */
export function secretRows(
  container: string,
  keys: readonly string[],
  revealed?: Readonly<Record<string, { value: string }>>,
): EnvRow[] {
  return keys.map((key) => {
    const value = revealed?.[key]?.value
    return {
      id: `secret/${key}`,
      container,
      name: key,
      value: value ?? "",
      was: value === undefined ? { name: key, secret: true } : { name: key, value, secret: true },
      removed: false,
      secret: true,
      hidden: value === undefined,
    }
  })
}

/** `rows` once the Secret's values are read: a hidden row shows the stored value, and a key no
 * row holds yet is added to `container`. */
export function withRevealed(
  rows: readonly EnvRow[],
  revealed: Readonly<Record<string, { value: string }>>,
  container: string,
): EnvRow[] {
  const shown = rows.map((row) => {
    const value = row.hidden && row.was ? revealed[row.was.name]?.value : undefined
    return value === undefined || !row.was
      ? row
      : { ...row, value, was: { ...row.was, value }, hidden: false }
  })
  const held = new Set(rows.flatMap((row) => (row.was?.secret ? [row.was.name] : [])))
  const missing = Object.keys(revealed).filter((key) => !held.has(key))
  return [...shown, ...secretRows(container, missing, revealed)]
}

export interface OwnSecret {
  workload: Schemas.WorkloadRef
  /** The container that reads it, or would. */
  container: string
  /** It is in the project. */
  exists: boolean
  /** The container reads every key of it already (`envFrom`). */
  imported: boolean
}

/** The changes that make `edits` in the service's Secret: made first when missing, and read
 * by the container when it does not read it yet. */
export function ownSecretChanges(
  secret: OwnSecret,
  edits: readonly Schemas.DataEdit[],
): Schemas.Change[] {
  if (edits.length === 0) return []
  const name = ownSecret(secret.workload.name)
  const sets = edits.filter((edit) => edit.op === "set")
  const write: Schemas.Change = secret.exists
    ? { op: "data", kind: "Secret", name, changes: [...edits] }
    : {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name, labels: { "app.kubernetes.io/name": secret.workload.name } },
          type: "Opaque",
          stringData: Object.fromEntries(sets.map((edit) => [edit.key, edit.value ?? ""])),
        },
      }
  const read: Schemas.Change[] =
    secret.imported || sets.length === 0
      ? []
      : [
          {
            op: "envImport",
            workload: secret.workload,
            container: secret.container,
            kind: "Secret",
            name,
          },
        ]
  return [write, ...read]
}

/** The editor's rows: the containers' `env` and the service Secret's keys, with the changes the
 * draft already holds for them applied. */
export function startRows({
  literal,
  secret,
  staged,
  workload,
  own,
  fallback,
  newRow,
}: {
  literal: { container: string; env: Schemas.EnvVar }[]
  secret: EnvRow[]
  staged: readonly Schemas.Change[]
  workload: Schemas.WorkloadRef
  own: { name: string; container: string }
  fallback: string
  newRow: (container: string) => EnvRow
}): EnvRow[] {
  let rows: EnvRow[] = [
    ...literal.map(({ container, env }) => ({
      id: `${container}/${env.name}`,
      container,
      name: env.name,
      value: env.value ?? "",
      was: { name: env.name, value: env.value ?? "" },
      removed: false,
    })),
    ...secret,
  ]
  const apply = (
    container: string,
    secret: boolean,
    name: string,
    remove: boolean,
    value?: string | null,
  ) => {
    const at = rows.findIndex(
      (r) => r.container === container && Boolean(r.secret) === secret && r.was?.name === name,
    )
    if (remove) rows = rows.map((r, i) => (i === at ? { ...r, removed: true } : r))
    else if (at !== -1)
      rows = rows.map((r, i) => (i === at ? { ...r, value: value ?? "", hidden: false } : r))
    else rows = [...rows, { ...newRow(container), name, value: value ?? "", secret }]
  }
  for (const change of staged) {
    if (
      change.op === "env" &&
      change.workload.kind === workload.kind &&
      change.workload.name === workload.name
    )
      for (const edit of change.changes)
        apply(change.container ?? fallback, false, edit.name, edit.op === "remove", edit.value)
    if (change.op === "data" && change.kind === "Secret" && change.name === own.name)
      for (const edit of change.changes)
        apply(own.container, true, edit.key, edit.op === "remove", edit.value)
  }
  return rows
}
