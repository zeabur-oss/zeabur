// The ChartConfig carries labels only: shadcn's ChartStyle would write a <style> through
// `dangerouslySetInnerHTML`, which Trusted Types refuses.
import { useRef, useState } from "react"
import {
  CartesianGrid,
  Line,
  LineChart,
  ReferenceDot,
  ReferenceLine,
  XAxis,
  YAxis,
  type DotItemDotProps,
  type SyncMethod,
} from "recharts"

import { useI18n } from "@/i18n"
import { cn } from "@/lib/utils"
import { MarkShape, type TrendProps } from "@/routes/service/trend-mark"
import {
  ChartContainer,
  ChartTooltip,
  ChartTooltipContent,
  type ChartConfig,
} from "@zeabur-oss/design-system/components/chart"

function niceCeil(value: number, unit: number): number {
  const units = value / unit
  if (units <= 1) return unit
  const power = 10 ** Math.floor(Math.log10(units))
  for (const step of [1, 1.5, 2, 2.5, 3, 4, 5, 6, 8])
    if (step * power >= units) return step * power * unit
  return 10 * power * unit
}

/** The time of this chart closest to the one pointed at in another, whose steps may differ. */
const closest: SyncMethod = (ticks, { activeLabel }) => {
  const off = (index: number) => Math.abs(Number(ticks[index]?.value) - Number(activeLabel))
  return ticks.reduce((best, _, index) => (off(index) < off(best) ? index : best), 0)
}

/** A dot where a value has none beside it, which a line would not show. */
const lonely = (values: (number | null)[], colour: string) => (dot: DotItemDotProps) => {
  const alone = (values[dot.index - 1] ?? null) === null && (values[dot.index + 1] ?? null) === null
  return alone && (values[dot.index] ?? null) !== null ? (
    <circle key={dot.index} cx={dot.cx} cy={dot.cy} r={2} fill={colour} />
  ) : (
    <g key={dot.index} />
  )
}

/** A line's name may hold a `.`, which Recharts reads as a path. */
const key = (index: number) => `s${index}`

function useTimeFormats(span: number) {
  const { locale, timeZone } = useI18n()
  const time = { hour: "2-digit", minute: "2-digit", hour12: false, timeZone } as const
  const axis = new Intl.DateTimeFormat(
    locale,
    span > 86_400 ? { month: "numeric", day: "numeric", timeZone } : time,
  )
  const full = new Intl.DateTimeFormat(locale, { month: "short", day: "numeric", ...time })
  return {
    axis: (seconds: number) => axis.format(new Date(seconds * 1000)),
    full: (seconds: number) => full.format(new Date(seconds * 1000)),
  }
}

export default function TrendChart({
  times,
  lines,
  guides,
  marks,
  format,
  tick,
  unit,
  most = Infinity,
  label,
  pick,
}: TrendProps) {
  const time = useTimeFormats((times.at(-1) ?? 0) - (times[0] ?? 0))
  const rows = times.map((at, i) => ({
    time: at,
    ...Object.fromEntries(lines.map((line, j) => [key(j), line.values[i] ?? null])),
  }))
  const config: ChartConfig = Object.fromEntries(
    lines.map((line, j) => [key(j), { label: line.name }]),
  )
  const values = lines.flatMap((line) => line.values).filter((v) => v !== null)
  const top = [...values, ...guides.map((g) => g.value)].reduce((a, b) => Math.max(a, b), 0)
  const axisTop = Math.min(niceCeil(top * 1.05, unit), most)
  // The charts show their tooltips together; only the one pointed at can be pressed.
  const [pointed, setPointed] = useState(false)
  // A finger shows a point first and opens it with a second tap.
  const touched = useRef<{ touch: boolean; at?: number }>({ touch: false })
  const press = (at: number) => {
    const { touch, at: before } = touched.current
    touched.current.at = at
    if (!touch || before === at) pick?.open(at)
  }
  return (
    <ChartContainer
      config={config}
      className={cn("aspect-auto h-44 w-full", pick && "[&_svg]:cursor-pointer")}
      aria-label={label}
      onPointerEnter={() => setPointed(true)}
      onPointerLeave={() => setPointed(false)}
      onPointerDown={(event) => {
        touched.current.touch = event.pointerType === "touch"
      }}
    >
      <LineChart
        data={rows}
        syncId="usage"
        syncMethod={closest}
        accessibilityLayer
        onClick={({ activeLabel }) => {
          if (activeLabel !== undefined) press(Number(activeLabel))
        }}
        margin={{ top: 12, right: 8, bottom: 0, left: 0 }}
      >
        <CartesianGrid vertical={false} />
        <XAxis
          dataKey="time"
          type="number"
          scale="time"
          domain={["dataMin", "dataMax"]}
          tickFormatter={time.axis}
          tickLine={false}
          axisLine={false}
          minTickGap={32}
        />
        <YAxis
          domain={[0, axisTop]}
          ticks={[0, axisTop / 2, axisTop]}
          tickFormatter={tick}
          tickLine={false}
          axisLine={false}
          width={64}
        />
        {guides.map((g) => (
          <ReferenceLine
            key={g.kind}
            y={g.value}
            stroke={g.kind === "max" ? "var(--fail)" : "var(--muted-foreground)"}
            strokeDasharray={g.kind === "max" ? "6 4" : "2 4"}
            ifOverflow="extendDomain"
          />
        ))}
        <ChartTooltip
          cursor
          isAnimationActive={false}
          content={
            <ChartTooltipContent
              labelFormatter={(_, payload) => {
                const at = payload?.[0]?.payload?.time
                if (typeof at !== "number") return ""
                return (
                  <>
                    {time.full(at)}
                    {pick && pointed ? (
                      <span className="block font-normal text-muted-foreground">{pick.hint}</span>
                    ) : null}
                  </>
                )
              }}
              formatter={(value, name) => (
                <span className="flex w-full items-center justify-between gap-4">
                  <span className="font-mono text-muted-foreground" translate="no">
                    {config[String(name)]?.label}
                  </span>
                  <span className="font-mono tabular-nums">{format(Number(value))}</span>
                </span>
              )}
            />
          }
        />
        {lines.map((line, j) => (
          <Line
            key={line.id}
            dataKey={key(j)}
            type="linear"
            stroke={line.colour}
            strokeOpacity={line.past ? 0.5 : 1}
            strokeWidth={1.5}
            dot={lonely(line.values, line.colour)}
            connectNulls={false}
            isAnimationActive={false}
          />
        ))}
        {marks.map((mark) => (
          <ReferenceDot
            key={`${mark.id}@${mark.at}`}
            x={mark.at}
            y={0}
            r={5}
            shape={({ cx, cy }: { cx?: number; cy?: number }) => (
              <MarkShape kind={mark.kind} x={cx ?? 0} y={cy ?? 0} />
            )}
            ifOverflow="visible"
          />
        ))}
      </LineChart>
    </ChartContainer>
  )
}
