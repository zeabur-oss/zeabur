import type { ReactNode } from "react"

export interface TrendLine {
  id: string
  name: string
  values: (number | null)[]
  colour: string
  /** Of something that no longer runs: faded, and counted instead of named in the legend. */
  past?: boolean
}

export interface TrendGuide {
  kind: "reserved" | "max"
  value: number
  text: string
}

export interface TrendMark {
  id: string
  at: number
  kind: "oom" | "restart"
}

/** A stretch of time behind the lines. */
export interface TrendSpan {
  from: number
  to: number
  kind: "down" | "unchecked"
}

export interface TrendProps {
  /** Unix seconds, oldest first; every line has a value or `null` for each. */
  times: number[]
  lines: TrendLine[]
  guides: TrendGuide[]
  marks: TrendMark[]
  spans?: TrendSpan[]
  /** `false` where the title already names the only line. */
  legend?: boolean
  format: (value: number) => string
  /** A value on the axis. */
  tick: (value: number) => string
  /** The step the axis is rounded to and the least it shows: 1 (a millicore) for CPU, 2²⁰ (a MiB)
   * for memory. */
  unit: number
  /** The highest value there can be, such as 1 for a share. */
  most?: number
  label: string
  /** Opens what a point stands for; `hint` says what in the point's tooltip. */
  pick?: { hint: string; open: (seconds: number) => void }
}

/** What the chart draws of `pick`: `trend.tsx` says when a point can be pressed. */
export interface ChartProps extends Omit<TrendProps, "pick"> {
  hint?: ReactNode
  onPress?: (seconds: string | number | undefined) => void
}

/** Running out of memory is a triangle and another restart a dot, so shape tells them apart. */
export function MarkShape({ kind, x, y }: { kind: TrendMark["kind"]; x: number; y: number }) {
  return kind === "oom" ? (
    <path
      d={`M${x} ${y - 5.5}L${x + 5.5} ${y + 4}H${x - 5.5}Z`}
      fill="var(--fail)"
      stroke="var(--card)"
      strokeWidth={1.5}
    />
  ) : (
    <circle cx={x} cy={y} r={4} fill="var(--warn)" stroke="var(--card)" strokeWidth={1.5} />
  )
}
