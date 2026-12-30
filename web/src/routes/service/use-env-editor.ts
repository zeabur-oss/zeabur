import { useRef, useState } from "react"

import type { Schemas } from "@/api/client"
import { covers, useDraft, useHold } from "@/components/plan/draft"
import { useT, type Translate } from "@/i18n"
import { disconnection } from "@/model/connect"
import type { DatabaseSummary } from "@/model/databases"
import {
  changesOf,
  fromDotenv,
  isBlank,
  keyEditsOf,
  parseDotenv,
  pasteInto,
  problemsOf,
  rowsAfter,
  rowState,
  toDotenv,
  type EnvRow,
  type KeyRef,
  type Parsed,
} from "@/model/env-edit"
import { keyChanges, isEditable, moveRow, startRows, takenKeysOf } from "@/model/env-sources"
import type { Service } from "@/model/service"

const placeOf = (container: string, name: string) => `${container}/${name}`

/** The names a database or Kubernetes sets, by container. */
const takenNames = (service: Service, databases: DatabaseSummary[]) =>
  new Map(
    service.containers.map((c) => [
      c.name,
      new Set(c.env.filter((env) => !isEditable(c, env, databases)).map((env) => env.name)),
    ]),
  )

/** Removing a database's variable disconnects it, with the variable that needs it. */
const disconnectsOf = (
  service: Service,
  edits: ReturnType<typeof changesOf>,
  databases: DatabaseSummary[],
) =>
  edits.flatMap(({ container, changes }) => {
    const env = service.containers.find((c) => c.name === container)?.env ?? []
    return changes.flatMap(({ op, name }) => {
      if (op !== "remove") return []
      const found = disconnection(name, env, databases, changes)
      return found ? [{ container, ...found }] : []
    })
  })

/** The rows as `text` says. While a line can't be read, they stay as they were. */
function readText(rows: EnvRow[], container: string, text?: string) {
  if (text === undefined) return { unread: [], readable: true, effective: rows }
  const parsed = parseDotenv(text)
  const read = fromDotenv(rows, container, parsed)
  return { unread: parsed.unread, readable: read !== undefined, effective: read ?? rows }
}

type Disconnect = ReturnType<typeof disconnectsOf>[number]

function envChanges(
  service: Service,
  edits: ReturnType<typeof changesOf>,
  disconnects: Disconnect[],
): Schemas.Change[] {
  const workload = { kind: service.kind, name: service.name }
  return edits.map(({ container, changes: mine }): Schemas.Change => {
    const going = new Set(
      disconnects.filter((d) => d.container === container).flatMap((d) => d.names),
    )
    const extra = [...going]
      .filter((name) => !mine.some((edit) => edit.name === name))
      .map((name): Schemas.EnvEdit => ({ op: "remove", name }))
    return { op: "env", workload, container, changes: [...extra, ...mine] }
  })
}

/** The Secrets and ConfigMaps that stay when a variable that reads them goes. */
const keptObjects = (rows: readonly EnvRow[]) =>
  rows.flatMap((row) => (row.removed && row.was?.from ? [row.was.from.name] : []))

/** Why the edits can't be reviewed yet. */
function blockedBy(t: Translate, unread: number[], problems: number) {
  if (unread.length > 0) return t("vars.unread", unread)
  return problems > 0 ? t("vars.blocked", problems) : undefined
}

const holdOf = (
  workload: Schemas.WorkloadRef,
  changes: Schemas.Change[],
  blocked: string | undefined,
  notes: string[],
  applied: () => void,
) => ({
  changes,
  blocked,
  scope: { ops: ["env" as const], workload },
  notes: notes.length > 0 ? notes : undefined,
  applied,
})

/** The service's own variables as rows that are edited in the list or as text. What was typed
 * waits in the page's draft; until something is, the rows follow the cluster. */
export function useEnvEditor({
  service,
  databases,
  exists,
  valueOf,
  disconnectNote,
}: {
  service: Service
  databases: DatabaseSummary[]
  /** Whether a Secret or ConfigMap of the project exists. */
  exists: (kind: KeyRef["kind"], name: string) => boolean
  valueOf: (ref: KeyRef) => string | undefined
  disconnectNote: (database: DatabaseSummary) => string
}) {
  const t = useT()
  const draft = useDraft()
  const [editing, setEditing] = useState<{ rows: EnvRow[]; text?: string }>()
  const textRef = useRef<HTMLTextAreaElement>(null)
  const [asText, setAsText] = useState(false)
  const [openId, setOpenId] = useState<string>()
  const nextId = useRef(0)
  const newId = () => `new-${nextId.current++}`

  const workload = { kind: service.kind, name: service.name }
  const fallback = service.containers[0]?.name ?? ""
  const rows =
    editing?.rows ??
    startRows({
      entries: service.containers.flatMap((c) =>
        c.env
          .filter((env) => isEditable(c, env, databases))
          .map((env) => ({ container: c.name, env })),
      ),
      staged: draft?.changes ?? [],
      workload,
      fallback,
    })
  const { unread, readable, effective } = readText(rows, fallback, editing?.text)
  const problems = problemsOf(effective, takenNames(service, databases))
  const edits = editing ? changesOf(effective) : []
  const disconnects = disconnectsOf(service, edits, databases)
  const going = new Set(disconnects.flatMap((d) => d.names.map((n) => placeOf(d.container, n))))

  const blocked = blockedBy(t, unread, problems.size)
  const notes = [
    ...new Set([
      ...disconnects.map((d) => disconnectNote(d.database)),
      ...keptObjects(effective).map((name) => t("vars.referenceKept", name)),
    ]),
  ]
  const changes = () => [
    ...envChanges(service, edits, disconnects),
    ...keyChanges(keyEditsOf(effective), exists),
  ]
  const applied = () =>
    setEditing((now) => {
      if (!now || now === editing) return undefined
      // The text stands for every row, also those it added.
      return { ...now, rows: rowsAfter(now.text === undefined ? now.rows : effective, effective) }
    })
  useHold("variables", editing && holdOf(workload, changes(), blocked, notes, applied))

  const staged = (draft?.changes ?? []).some((edit) => covers({ ops: ["env"], workload }, edit))
  /** Rows that all stand as in the cluster are not kept, so they follow it again. */
  const change = (next: readonly EnvRow[]) => {
    const same = !staged && next.every((row) => rowState(row) === "same")
    setEditing(same ? undefined : { rows: [...next] })
  }
  const filled = () => effective.filter((row) => !isBlank(row))
  const setRemoved = (container: string, name: string, removed: boolean) => {
    const names = disconnects.find((d) => d.container === container && d.names.includes(name))
      ?.names ?? [name]
    change(
      filled().map((row) =>
        row.container === container && row.was && names.includes(row.was.name)
          ? { ...row, removed }
          : row,
      ),
    )
  }

  return {
    rows: effective,
    edits,
    openId,
    problems,
    blocked,
    text: editing?.text ?? toDotenv(rows),
    /** The keys a move must not write. */
    takenKeys: takenKeysOf({ rows: effective, draft }),
    isGoing: (container: string, name: string) => going.has(placeOf(container, name)),
    asText,
    textRef,
    view: (next: "text" | "list" | "add") => {
      if (!readable) {
        textRef.current?.focus()
        return
      }
      setAsText(next === "text")
      if (next !== "add") {
        change(filled())
        setOpenId(undefined)
        return
      }
      const id = newId()
      change([{ id, container: fallback, name: "", value: "", removed: false }, ...filled()])
      setOpenId(id)
    },
    open: (id: string) => {
      change(filled())
      setOpenId(id)
    },
    close: () => {
      change(filled())
      setOpenId(undefined)
    },
    update: (row: EnvRow) => change(effective.map((r) => (r.id === row.id ? row : r))),
    paste: (row: EnvRow, lines: Parsed["entries"]) => {
      change(pasteInto(effective, row.id, lines, newId))
      setOpenId(undefined)
    },
    move: (id: string, to: KeyRef | undefined) => change(moveRow(effective, id, to, valueOf)),
    remove: (row: EnvRow) =>
      row.was
        ? setRemoved(row.container, row.was.name, true)
        : change(filled().filter((r) => r.id !== row.id)),
    undo: (container: string, name: string) => setRemoved(container, name, false),
    write: (text: string) => (text === toDotenv(rows) ? change(rows) : setEditing({ rows, text })),
  }
}

export type EnvEditor = ReturnType<typeof useEnvEditor>
