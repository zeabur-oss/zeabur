// A line diff of two texts, for a plan's before and after and for two releases, which the server
// writes as YAML. The diff stays here: the Releases tab compares any two releases the person
// picks, so the server would have to send every pair.

export type DiffLine = { kind: "same" | "add" | "remove"; text: string }

/** Larger tables freeze the page. */
const MAX_CELLS = 4_000_000

/** A line diff (longest common subsequence), unchanged lines included. Where the lines between the
 * equal start and end are too many for one, a line that both have only once splits them. */
export const diffLines = (before: string, after: string): DiffLine[] =>
  diff(before ? before.split("\n") : [], after ? after.split("\n") : [])

const same = (text: string): DiffLine => ({ kind: "same", text })

function diff(a: string[], b: string[]): DiffLine[] {
  let head = 0
  while (head < a.length && head < b.length && a[head] === b[head]) head++
  let tail = 0
  while (tail < a.length - head && tail < b.length - head && a.at(-1 - tail) === b.at(-1 - tail))
    tail++
  return [
    ...a.slice(0, head).map(same),
    ...between(a.slice(head, a.length - tail), b.slice(head, b.length - tail)),
    ...a.slice(a.length - tail).map(same),
  ]
}

/** The line nearest to the middle of `a` that `a` and `b` each have once: where it is in both. */
function anchor(a: string[], b: string[]): [number, number] | undefined {
  const once = (lines: string[]) => {
    const at = new Map<string, number>()
    lines.forEach((line, i) => at.set(line, at.has(line) ? -1 : i))
    return at
  }
  const inB = once(b)
  const middle = a.length / 2
  let best: [number, number] | undefined
  for (const [line, i] of once(a)) {
    const j = inB.get(line) ?? -1
    if (i < 0 || j < 0) continue
    if (!best || Math.abs(i - middle) < Math.abs(best[0] - middle)) best = [i, j]
  }
  return best
}

function between(a: string[], b: string[]): DiffLine[] {
  if (a.length * b.length > MAX_CELLS) {
    const at = anchor(a, b)
    if (at)
      return [
        ...diff(a.slice(0, at[0]), b.slice(0, at[1])),
        ...diff(a.slice(at[0]), b.slice(at[1])),
      ]
    return [
      ...a.map((text): DiffLine => ({ kind: "remove", text })),
      ...b.map((text): DiffLine => ({ kind: "add", text })),
    ]
  }
  const n = a.length
  const m = b.length
  const lengths = commonLengths(a, b)
  // Every index below is inside 0..n of `a` and 0..m of `b`: the loops stop at n and m.
  /* oxlint-disable typescript/no-non-null-assertion */
  const out: DiffLine[] = []
  let i = 0
  let j = 0
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      out.push({ kind: "same", text: a[i]! })
      i++
      j++
    } else if (lengths[i + 1]![j]! >= lengths[i]![j + 1]!)
      out.push({ kind: "remove", text: a[i++]! })
    else out.push({ kind: "add", text: b[j++]! })
  }
  while (i < n) out.push({ kind: "remove", text: a[i++]! })
  while (j < m) out.push({ kind: "add", text: b[j++]! })
  /* oxlint-enable typescript/no-non-null-assertion */
  return out
}

/** `[i][j]`: the length of the longest common subsequence of `a[i..]` and `b[j..]`. */
function commonLengths(a: string[], b: string[]): Uint32Array[] {
  const n = a.length
  const m = b.length
  // Every index below is inside the table's n + 1 rows of m + 1 cells.
  /* oxlint-disable typescript/no-non-null-assertion */
  const lengths = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1))
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--)
      lengths[i]![j] =
        a[i] === b[j]
          ? lengths[i + 1]![j + 1]! + 1
          : Math.max(lengths[i + 1]![j]!, lengths[i]![j + 1]!)
  /* oxlint-enable typescript/no-non-null-assertion */
  return lengths
}

/** The changed lines with `context` unchanged lines around each change; `null` marks a gap. */
export function hunks(diff: DiffLine[], context = 3): (DiffLine | null)[] {
  const keep = new Uint8Array(diff.length)
  diff.forEach((line, index) => {
    if (line.kind === "same") return
    for (let k = Math.max(0, index - context); k <= Math.min(diff.length - 1, index + context); k++)
      keep[k] = 1
  })
  const out: (DiffLine | null)[] = []
  let gap = false
  diff.forEach((line, index) => {
    if (keep[index]) {
      if (gap && out.length > 0) out.push(null)
      gap = false
      out.push(line)
    } else gap = true
  })
  return out
}
