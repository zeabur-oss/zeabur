// Where a position in YAML is, read from the lines alone, for text that is still being typed and
// does not parse: the field path from the indentation, and what is written on the line.
import type { Step } from "@/model/kind-schema"

const LINE = /^(\s*)((?:- +)*)(?:("[^"]*"|'[^']*'|[^\s#:'"][^:#]*?)(:)(?=\s|$))?/

interface Line {
  /** Where the first dash or the key starts. */
  indent: number
  /** Where the key or the item's value starts. */
  column: number
  dashes: number
  key?: string
}

function read(text: string): Line {
  const [, spaces = "", dashes = "", key, colon] = LINE.exec(text) ?? []
  return {
    indent: spaces.length,
    column: spaces.length + dashes.length,
    dashes: dashes.split("-").length - 1,
    key: colon ? key?.replace(/^["']|["']$/g, "") : undefined,
  }
}

const isText = (line: string) => {
  const trimmed = line.trim()
  return trimmed !== "" && !trimmed.startsWith("#")
}

/** The path of the mapping or list that holds what starts at `column` of `lines[index]`, and the
 * other keys of that mapping. */
export function holderOf(
  lines: readonly string[],
  index: number,
  column: number,
): { path: Step[]; keys: string[] } {
  const path: Step[] = []
  const keys = new Set<string>()
  siblingsBelow(lines, index, column, keys)
  let at = column
  /** Whether keys at `at` are still in the mapping of the position. */
  let beside = true
  const enterItem = (line: Line) => {
    path.unshift(...Array<Step>(line.dashes).fill(null))
    // A list may start at the column of the key that holds it.
    at = line.indent + 1
    beside = false
  }
  const climb = (line: Line) => {
    if (line.column > at) return
    if (line.column < at) {
      if (line.key === undefined) return
      path.unshift(line.key)
      beside = false
      at = line.column
    } else if (beside && line.key !== undefined) keys.add(line.key)
    if (line.dashes > 0) enterItem(line)
  }
  const own = read(lines[index] ?? "")
  if (own.dashes > 0) enterItem(own)
  for (const text of lines.slice(0, index).toReversed()) {
    if (at === 0 && !beside) break
    if (isText(text)) climb(read(text))
  }
  return { path, keys: [...keys] }
}

function siblingsBelow(lines: readonly string[], index: number, column: number, keys: Set<string>) {
  for (const text of lines.slice(index + 1)) {
    if (!isText(text)) continue
    const line = read(text)
    if (line.indent < column) return
    if (line.column === column && line.key !== undefined) keys.add(line.key)
  }
}

/** What is being written at `offset` of a line. */
export type Writing =
  | { type: "key"; /** Where it starts on the line. */ from: number; text: string }
  | { type: "value"; from: number; text: string; key: string; keyFrom: number }

export function writingAt(line: string, offset: number): Writing | undefined {
  const before = line.slice(0, offset)
  if (/(^|\s)#/.test(before)) return undefined
  const { column } = read(line)
  if (offset < column) return undefined
  const value = /^(\s*(?:- +)*)("[^"]*"|'[^']*'|[^\s:'"]+):\s+(\S*)$/.exec(before)
  if (value) {
    const [, lead = "", key = "", text = ""] = value
    return {
      type: "value",
      from: offset - text.length,
      text,
      key: key.replace(/^["']|["']$/g, ""),
      keyFrom: lead.length,
    }
  }
  const key = /^\s*(?:- +)*([\w.$/-]*)$/.exec(before)
  return key ? { type: "key", from: offset - (key[1] ?? "").length, text: key[1] ?? "" } : undefined
}

/** The key written on a line and where it starts. */
export function keyOn(line: string): { key: string; from: number } | undefined {
  const { key, column } = read(line)
  return key === undefined ? undefined : { key, from: column }
}
