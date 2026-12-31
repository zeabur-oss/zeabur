// The Variables tab's editor: the containers' `env` entries as rows to edit, add and remove. A
// row's value can move into a Secret key and back; a row that reads a key is read-only here.
import type { Schemas } from "@/api/client"

/** A key of a Secret or ConfigMap that a variable reads (`valueFrom`). */
export interface KeyRef {
  kind: "Secret" | "ConfigMap"
  name: string
  key: string
}

export type EnvValueFrom = Extract<Schemas.EnvEdit, { valueFrom: unknown }>["valueFrom"]

/** An edit that writes a key. */
export type KeySet = Extract<Schemas.DataEdit, { value: string }>

/** The `valueFrom` that reads the key. */
export const readsKey = ({ kind, name, key }: KeyRef): EnvValueFrom =>
  kind === "Secret" ? { secretKeyRef: { name, key } } : { configMapKeyRef: { name, key } }

export const sameRef = (a?: KeyRef, b?: KeyRef) =>
  a === b || (a?.kind === b?.kind && a?.name === b?.name && a?.key === b?.key)

export interface EnvRow {
  id: string
  container: string
  name: string
  /** The value in `env`, or the value a moved row writes into its key. A row that reads a key
   * holds none: it is read-only here and edited in its Secret or ConfigMap. */
  value: string
  /** As in the cluster; absent for an added row. */
  was?: { name: string; value?: string; from?: KeyRef }
  removed: boolean
  /** The key the variable reads (`valueFrom`) instead of a value in `env`. */
  from?: KeyRef
  /** Moved into `from` here: saving writes `value` into that key. */
  moved?: boolean
}

export type RowState = "same" | "changed" | "added" | "removed"

export type RowProblem = "empty" | "invalid" | "duplicate" | "taken"

/** Kubernetes also accepts dots and dashes, which a shell cannot read. */
const nameRule = /^[-._a-zA-Z][-._a-zA-Z0-9]*$/

const valueChanged = (row: EnvRow) => !row.from && row.value !== row.was?.value

export function rowState(row: EnvRow): RowState {
  if (!row.was) return "added"
  if (row.removed) return "removed"
  return row.name === row.was.name && sameRef(row.from, row.was.from) && !valueChanged(row)
    ? "same"
    : "changed"
}

/** An added row nothing has been typed in. */
export const isBlank = (row: EnvRow) => !row.was && row.name.trim() === "" && row.value === ""

const live = (row: EnvRow) => !row.removed && !isBlank(row)

/** What is wrong with each edited row's name; `taken` holds, by container, the names another
 * source (a database, Kubernetes) already sets. A row as stored has no problem. */
export function problemsOf(
  rows: readonly EnvRow[],
  taken: ReadonlyMap<string, ReadonlySet<string>>,
): Map<string, RowProblem> {
  const counts = new Map<string, number>()
  for (const row of rows.filter(live)) {
    const key = `${row.container}/${row.name.trim()}`
    counts.set(key, (counts.get(key) ?? 0) + 1)
  }
  const problems = new Map<string, RowProblem>()
  for (const row of rows.filter((row) => live(row) && rowState(row) !== "same")) {
    const name = row.name.trim()
    if (name === "") problems.set(row.id, "empty")
    else if (!nameRule.test(name)) problems.set(row.id, "invalid")
    else if ((counts.get(`${row.container}/${name}`) ?? 0) > 1) problems.set(row.id, "duplicate")
    else if (taken.get(row.container)?.has(name)) problems.set(row.id, "taken")
  }
  return problems
}

/** `rows` once `applied`, the rows as they were reviewed, is in the cluster: only what was changed
 * since is an edit of them. */
export function rowsAfter(rows: readonly EnvRow[], applied: readonly EnvRow[]): EnvRow[] {
  const made = new Map(applied.filter((row) => !isBlank(row)).map((row) => [row.id, row]))
  return rows.flatMap((row): EnvRow[] => {
    const now = made.get(row.id)
    if (!now) return [row]
    if (now.removed) return row.removed ? [] : [{ ...row, was: undefined }]
    const { name, value, from } = keepsName(now)
    const written = row.moved && row.value === value && sameRef(row.from, from)
    return [
      {
        ...row,
        ...(written ? { value: "", moved: false } : {}),
        was: { name: name.trim(), value: from ? undefined : value, from },
      },
    ]
  })
}

/** The `env` entry a row sets: its value, or a reference to its key. */
function entryOf(row: EnvRow): Schemas.EnvEdit {
  const name = row.name.trim()
  return row.from
    ? { name, op: "set", valueFrom: readsKey(row.from) }
    : { name, op: "set", value: row.value }
}

/** A row that reads a key keeps its name: setting it again would rebuild the reference and drop
 * what the editor doesn't hold, such as `optional`. */
const keepsName = (row: EnvRow): EnvRow =>
  row.was && keepsNameOf(row) ? { ...row, name: row.was.name } : row

/** Whether the row reads a key that was there before the editor opened, so it keeps its name. */
const keepsNameOf = (row: EnvRow) => row.from !== undefined && !row.moved && row.was !== undefined

/** The `env` edits of each container that has any: removals first, then what is set. A row
 * moved into or out of a key keeps its place in `env`; a new value of a referenced key changes
 * the key, not `env`. */
export function changesOf(
  rows: readonly EnvRow[],
): { container: string; changes: Schemas.EnvEdit[] }[] {
  const containers = [...new Set(rows.map((row) => row.container))]
  return containers.flatMap((container) => {
    const mine = rows.filter((row) => row.container === container).map(keepsName)
    const sets = mine.filter(
      (row) =>
        live(row) &&
        (!row.was ||
          row.name.trim() !== row.was.name ||
          !sameRef(row.from, row.was.from) ||
          valueChanged(row)),
    )
    const setNames = new Set(sets.map((row) => row.name.trim()))
    const removes = mine.flatMap((row) =>
      row.was && (row.removed || row.name.trim() !== row.was.name) && !setNames.has(row.was.name)
        ? [row.was.name]
        : [],
    )
    const changes: Schemas.EnvEdit[] = [
      ...removes.map((name): Schemas.EnvEdit => ({ name, op: "remove" })),
      ...sets.map(entryOf),
    ]
    return changes.length > 0 ? [{ container, changes }] : []
  })
}

/** The variables `changes` edit, by what happens to each; nothing when they edit anything else. */
export function variableEdits(
  changes: readonly Schemas.Change[],
  service: { containers: { name: string; env: { name: string }[] }[] },
) {
  if (changes.some(({ op }) => op !== "env" && op !== "create")) return undefined
  const edits = changes.flatMap((change) => {
    if (change.op !== "env") return []
    const own = service.containers.find((c) => c.name === change.container) ?? service.containers[0]
    const has = new Set(own?.env.map((env) => env.name))
    return change.changes.map((edit) => ({ ...edit, had: has.has(edit.name) }))
  })
  if (edits.length === 0) return undefined
  const named = (which: (edit: (typeof edits)[number]) => boolean) =>
    edits.filter(which).map((edit) => edit.name)
  return {
    added: named((edit) => edit.op === "set" && !edit.had),
    changed: named((edit) => edit.op === "set" && edit.had),
    removed: named((edit) => edit.op === "remove"),
  }
}

/** The keys to write, by object: the value of each row moved into a key. A removed or
 * moved-back row leaves its key in place. */
export function keyEditsOf(
  rows: readonly EnvRow[],
): { kind: KeyRef["kind"]; name: string; changes: KeySet[] }[] {
  const byObject = new Map<string, { kind: KeyRef["kind"]; name: string; changes: KeySet[] }>()
  for (const row of rows) {
    const from = row.from
    if (!from || !row.moved || !live(row)) continue
    const id = `${from.kind}/${from.name}`
    const entry = byObject.get(id) ?? { kind: from.kind, name: from.name, changes: [] }
    entry.changes.push({
      key: from.key,
      op: from.kind === "Secret" ? "add" : "set",
      value: row.value,
    })
    byObject.set(id, entry)
  }
  return [...byObject.values()]
}

export interface Parsed {
  entries: { name: string; value: string; line: number }[]
  /** Lines that are not `NAME=value`, a comment or blank, counted from 1. */
  unread: number[]
}

const escapes: Record<string, string> = { n: "\n", r: "\r", t: "\t", '"': '"', "\\": "\\" }

/** `.env` text: `NAME=value` lines, `export ` before a name, `#` comments, blank lines, values in
 * single quotes (as written) or double quotes (with `\n`, `\"`, `\\`, `\uXXXX`; may span lines). */
export function parseDotenv(text: string): Parsed {
  const entries: Parsed["entries"] = []
  const unread: number[] = []
  const lines = text.replace(/\r\n?/g, "\n").split("\n")
  for (let i = 0; i < lines.length; i++) {
    const line = i + 1
    const trimmed = (lines[i] ?? "").trim()
    if (trimmed === "" || trimmed.startsWith("#")) continue
    const statement = trimmed.replace(/^export\s+/, "")
    const equals = statement.indexOf("=")
    if (equals <= 0) {
      unread.push(line)
      continue
    }
    const name = statement.slice(0, equals).trim()
    const rest = statement.slice(equals + 1).trimStart()
    let value: string | undefined
    if (rest.startsWith('"')) {
      const quoted = doubleQuoted(lines, i, rest)
      i = quoted.end
      value = quoted.value
    } else if (rest.startsWith("'")) {
      value = /^'([^']*)'\s*(?:#.*)?$/.exec(rest)?.[1]
    } else {
      value = rest.replace(/\s+#.*$/, "").trimEnd()
    }
    if (value === undefined) {
      unread.push(line)
      continue
    }
    entries.push({ name, value, line })
  }
  return { entries, unread }
}

function doubleQuoted(lines: string[], end: number, rest: string) {
  let value = ""
  const tokens = /\\(?:u[0-9a-fA-F]{4}|.)|"/gs
  tokens.lastIndex = 1 // Skip the opening quote.
  for (;;) {
    const at = tokens.lastIndex
    const match = tokens.exec(rest)
    if (!match) {
      if (end + 1 >= lines.length) return { end, value: undefined }
      value += rest.slice(at) + "\n"
      rest = lines[++end] ?? ""
      continue
    }
    value += rest.slice(at, match.index)
    const token = match[0]
    if (token === '"') {
      const valid = /^\s*(?:#.*)?$/.test(rest.slice(tokens.lastIndex))
      return { end, value: valid ? value : undefined }
    }
    value +=
      token.length === 6
        ? String.fromCharCode(parseInt(token.slice(2), 16))
        : (escapes[token.slice(1)] ?? token)
  }
}

/** A value as one `.env` line can hold it. */
export function quote(value: string): string {
  return /[\s#"'\\]/.test(value) || value === "" ? JSON.stringify(value) : value
}

/** The `env` rows as text; rows that read a key stay out of it. */
export const toDotenv = (rows: readonly EnvRow[]) =>
  rows
    .filter((row) => live(row) && !row.from)
    .map((row) => `${row.name.trim()}=${quote(row.value)}`)
    .join("\n")

/** The rows `text` makes of one container's `env` rows: a name the cluster has keeps its row,
 * one it lacks is added, and a row the text leaves out is removed. Rows that read a key are
 * kept. */
export function fromDotenv(
  rows: readonly EnvRow[],
  container: string,
  { entries, unread }: Parsed,
): EnvRow[] | undefined {
  if (unread.length) return undefined
  const text = (row: EnvRow) => row.container === container && !row.from
  const own = rows.filter((row) => text(row) && row.was)
  const used = new Set<string>()
  const kept = new Map<string, EnvRow>()
  const added: EnvRow[] = []
  for (const entry of entries) {
    const row = own.find((r) => r.was?.name === entry.name && !used.has(r.id))
    if (row) {
      used.add(row.id)
      kept.set(row.id, {
        ...row,
        name: entry.name,
        value: entry.value,
        removed: false,
      })
    } else
      added.push({
        id: `text-${entry.line}`,
        container,
        name: entry.name,
        value: entry.value,
        removed: false,
      })
  }
  return [
    ...rows.filter((row) => !text(row)),
    ...own.map((row) => kept.get(row.id) ?? { ...row, removed: true }),
    ...added,
  ]
}

/** Pasted `NAME=value` lines put into `rows` from the row pasted in: the first fills that row, a
 * name another row has sets that row's value, and the rest are added after it. */
export function pasteInto(
  rows: readonly EnvRow[],
  at: string,
  entries: Parsed["entries"],
  newId: () => string,
): EnvRow[] {
  const target = rows.find((row) => row.id === at)
  if (!target) return [...rows]
  const result = [...rows]
  const [first, ...more] = entries
  if (!first) return result
  const index = result.findIndex((row) => row.id === at)
  result[index] = {
    ...target,
    name: first.name,
    value: first.value,
    removed: false,
    from: undefined,
    moved: false,
  }
  const extra: EnvRow[] = []
  for (const entry of more) {
    const same = result.findIndex(
      (row) =>
        row.container === target.container &&
        !row.removed &&
        (!row.from || row.moved) &&
        row.name.trim() === entry.name,
    )
    if (same !== -1) result[same] = { ...(result[same] as EnvRow), value: entry.value }
    else
      extra.push({
        id: newId(),
        container: target.container,
        name: entry.name,
        value: entry.value,
        removed: false,
      })
  }
  result.splice(index + 1, 0, ...extra)
  return result
}

/** Whether pasted text is `NAME=value` lines rather than a name. */
export function pastedLines(text: string): Parsed["entries"] | undefined {
  if (!text.includes("=") && !text.includes("\n")) return undefined
  const { entries } = parseDotenv(text)
  return entries.length > 0 ? entries : undefined
}
