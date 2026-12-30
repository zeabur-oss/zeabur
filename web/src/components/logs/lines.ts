import type { HistogramBucket } from "@/components/bits"
import { logTone } from "@/model/severity"

export type Severity = "error" | "warn" | "info" | "debug"

export interface Line {
  raw: string
  text: string
  time?: number
  source?: string
  severity: Severity
}

// oxlint-disable-next-line no-control-regex -- stripping escape sequences for matching
const ansi = /\u001b\[[0-?]*[ -/]*[@-~]/g
const stampRe = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2}))\s/

export function parseLine(raw: string, source?: string): Line {
  const match = raw.match(stampRe)
  const body = match ? raw.slice(match[0].length) : raw
  const plain = body.replace(ansi, "")
  const severity: Severity = /\b(error|err|fatal|panic|exception)\b/i.test(plain)
    ? "error"
    : /\b(warn|warning)\b/i.test(plain)
      ? "warn"
      : /\b(debug|trace)\b/i.test(plain)
        ? "debug"
        : "info"
  return {
    raw: body,
    text: plain,
    time: match?.[1] ? Date.parse(match[1]) : undefined,
    source,
    severity,
  }
}

/** The lines that hold `filter`, or with a leading `-` those that do not. */
export function matchLines(lines: Line[], filter: string): Line[] {
  const needle = filter.trim().toLowerCase()
  if (!needle) return lines
  const without = needle.startsWith("-") ? needle.slice(1) : ""
  return lines.filter((line) => {
    const text = line.text.toLowerCase()
    return without ? !text.includes(without) : text.includes(needle)
  })
}

export function countLevels(lines: Line[]): Record<Severity, number> {
  const counts: Record<Severity, number> = { error: 0, warn: 0, info: 0, debug: 0 }
  for (const line of lines) counts[line.severity]++
  return counts
}

const BUCKETS = 40

/** `matching` over the time `lines` span; lines without a time spread evenly. */
export function chartOf(lines: Line[], matching: Line[]) {
  const times = lines.map((l) => l.time).filter((x): x is number => x !== undefined)
  const span = times.length > 0 ? { from: times.reduce(min), to: times.reduce(max) } : undefined
  const buckets: HistogramBucket[] = Array.from({ length: BUCKETS }, () => ({
    error: 0,
    warning: 0,
    normal: 0,
  }))
  matching.forEach((line, i) => {
    const at =
      line.time !== undefined && span && span.to > span.from
        ? (line.time - span.from) / (span.to - span.from)
        : i / Math.max(matching.length - 1, 1)
    const bucket = buckets[Math.min(BUCKETS - 1, Math.floor(at * BUCKETS))]
    if (bucket) bucket[kindOf(line)]++
  })
  return { buckets, span }
}

const min = (a: number, b: number) => Math.min(a, b)
const max = (a: number, b: number) => Math.max(a, b)

function kindOf(line: Line): keyof HistogramBucket {
  const tone = logTone[line.severity]
  if (tone === "fail") return "error"
  return tone === "warn" ? "warning" : "normal"
}
