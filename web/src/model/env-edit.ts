// The Variables tab's editor: the variables set directly on a service's containers, and those
// in the service's own Secret, as rows to edit, add, remove and move between the two.
import type { Schemas } from "@/api/client"

export interface EnvRow {
  id: string
  container: string
  name: string
  value: string
  /** As in the cluster; absent for an added row. `value` is absent while a secret row's stored
   * value is unknown. */
  was?: { name: string; value?: string; secret?: boolean }
  removed: boolean
  /** Kept in the service's own Secret rather than in the container's `env`. */
  secret?: boolean
  /** A secret row whose value is not known here: it keeps the stored one until a new one is
   * typed, and cannot be renamed or moved before that. */
  hidden?: boolean
}

export type RowState = "same" | "changed" | "added" | "removed"

export type RowProblem = "empty" | "invalid" | "duplicate" | "taken"

/** Kubernetes also accepts dots and dashes, which a shell cannot read. */
const nameRule = /^[-._a-zA-Z][-._a-zA-Z0-9]*$/

export function rowState(row: EnvRow): RowState {
  if (!row.was) return "added"
  if (row.removed) return "removed"
  return row.name === row.was.name &&
    (row.hidden || row.value === row.was.value) &&
    Boolean(row.secret) === Boolean(row.was.secret)
    ? "same"
    : "changed"
}

/** An added row nothing has been typed in. */
const blank = (row: EnvRow) => !row.was && row.name.trim() === "" && row.value === ""

const live = (row: EnvRow) => !row.removed && !blank(row)

export const editedCount = (rows: readonly EnvRow[]) =>
  rows.filter((row) => !blank(row) && rowState(row) !== "same").length

/** What is wrong with each edited row's name; `taken` holds, by container, the names another
 * source (a Secret, a config file, Kubernetes) already sets. A row as stored has no problem: an
 * `env` entry may override a key that `envFrom` also gives. */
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

/** The names removed from `container`'s `env`; a removed key of the Secret is not one, even when
 * `env` also sets that name. */
export const removedFromEnv = (rows: readonly EnvRow[], container: string) =>
  rows.flatMap((row) =>
    row.container === container && row.removed && row.was && !row.was.secret ? [row.was.name] : [],
  )

/** The names `rows` set and the stored names they drop, in `env` or in the Secret. */
function edits(rows: readonly EnvRow[], secret: boolean) {
  const sets = rows
    .filter((row) => live(row) && Boolean(row.secret) === secret && rowState(row) !== "same")
    .map((row) => ({ name: row.name.trim(), value: row.value }))
  const setNames = new Set(sets.map((edit) => edit.name))
  const removes = rows.flatMap((row) =>
    row.was &&
    Boolean(row.was.secret) === secret &&
    (row.removed || row.name.trim() !== row.was.name || Boolean(row.secret) !== secret) &&
    !setNames.has(row.was.name)
      ? [row.was.name]
      : [],
  )
  return { sets, removes }
}

/** The `env` edits of each container that has any: removals first, then what is set. A row moved
 * into the Secret is removed here. */
export function changesOf(
  rows: readonly EnvRow[],
): { container: string; changes: Schemas.EnvEdit[] }[] {
  const containers = [...new Set(rows.map((row) => row.container))]
  return containers.flatMap((container) => {
    const { sets, removes } = edits(
      rows.filter((row) => row.container === container),
      false,
    )
    const changes: Schemas.EnvEdit[] = [
      ...removes.map((name): Schemas.EnvEdit => ({ name, op: "remove" })),
      ...sets.map(({ name, value }): Schemas.EnvEdit => ({ name, op: "set", value })),
    ]
    return changes.length > 0 ? [{ container, changes }] : []
  })
}

/** The edits of the service's own Secret: removals first, then what is set. A row moved out of
 * it is removed here, and a hidden row keeps its value. */
export function secretEditsOf(rows: readonly EnvRow[]): Schemas.DataEdit[] {
  const { sets, removes } = edits(rows, true)
  return [
    ...removes.map((key): Schemas.DataEdit => ({ key, op: "remove" })),
    ...sets.map(({ name, value }): Schemas.DataEdit => ({ key: name, op: "set", value })),
  ]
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
    let rest = statement.slice(equals + 1).trimStart()
    let value: string
    if (rest.startsWith('"')) {
      let out = ""
      let at = 1
      let closed = false
      for (;;) {
        while (at < rest.length) {
          const c = rest[at] as string
          if (c === '"') {
            closed = true
            break
          }
          if (c === "\\" && at + 1 < rest.length) {
            const next = rest[at + 1] as string
            if (next === "u" && /^[0-9a-fA-F]{4}$/.test(rest.slice(at + 2, at + 6))) {
              out += String.fromCharCode(parseInt(rest.slice(at + 2, at + 6), 16))
              at += 6
              continue
            }
            out += escapes[next] ?? `\\${next}`
            at += 2
            continue
          }
          out += c
          at++
        }
        if (closed || i + 1 >= lines.length) break
        i++
        out += "\n"
        rest = lines[i] ?? ""
        at = 0
      }
      if (!closed) {
        unread.push(line)
        continue
      }
      value = out
    } else if (rest.startsWith("'")) {
      const end = rest.indexOf("'", 1)
      if (end === -1) {
        unread.push(line)
        continue
      }
      value = rest.slice(1, end)
    } else {
      value = rest.replace(/\s+#.*$/, "").trimEnd()
    }
    entries.push({ name, value, line })
  }
  return { entries, unread }
}

/** A value as one `.env` line can hold it. */
export function quote(value: string): string {
  return /[\s#"'\\]/.test(value) || value === "" ? JSON.stringify(value) : value
}

/** The `env` rows as text; secret rows stay out of it. */
export const toDotenv = (rows: readonly EnvRow[]) =>
  rows
    .filter((row) => live(row) && !row.secret)
    .map((row) => `${row.name.trim()}=${quote(row.value)}`)
    .join("\n")

/** The rows `text` makes of one container's `env` rows: a name the cluster has keeps its row,
 * one it lacks is added, and a row the text leaves out is removed. Secret rows are kept. */
export function fromDotenv(
  rows: readonly EnvRow[],
  container: string,
  entries: Parsed["entries"],
): EnvRow[] {
  const text = (row: EnvRow) => row.container === container && !row.secret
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
        hidden: false,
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
    hidden: false,
  }
  const extra: EnvRow[] = []
  for (const entry of more) {
    const same = result.findIndex(
      (row) => row.container === target.container && !row.removed && row.name.trim() === entry.name,
    )
    if (same !== -1)
      result[same] = { ...(result[same] as EnvRow), value: entry.value, hidden: false }
    else
      extra.push({
        id: newId(),
        container: target.container,
        name: entry.name,
        value: entry.value,
        removed: false,
        secret: target.secret,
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
