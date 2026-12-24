// One line without axes: the page draws the one time axis under all its lanes.
import { Area, ComposedChart, Line, XAxis, YAxis } from "recharts"

import { ChartContainer } from "@zeabur-oss/design-system/components/chart"

export interface LaneChartProps {
  /** Unix seconds, oldest first; `values` has a value or `null` for each. */
  times: number[]
  values: (number | null)[]
  /** The most that could be used at each time. */
  limits?: (number | null)[]
  label: string
}

export default function LaneChart({ times, values, limits, label }: LaneChartProps) {
  // A rolling update runs more replicas for a moment; their limit may leave the lane.
  const highest = values.reduce<number>((top, v) => Math.max(top, v ?? 0), 0)
  const limit = limits?.findLast((v) => v !== null) ?? 0
  const top = Math.max(highest * 1.2, limit * 1.05) || 1
  return (
    <ChartContainer config={{}} role="img" aria-label={label} className="aspect-auto h-20 w-full">
      <ComposedChart
        data={times.map((time, i) => ({
          time,
          value: values[i] ?? null,
          limit: limits?.[i] ?? null,
        }))}
        margin={{ top: 0, right: 0, bottom: 0, left: 0 }}
      >
        <XAxis hide dataKey="time" type="number" domain={["dataMin", "dataMax"]} />
        <YAxis hide allowDataOverflow domain={[0, top]} />
        <Area
          dataKey="value"
          type="linear"
          stroke="var(--usage-normal)"
          strokeWidth={1.5}
          fill="var(--usage-normal)"
          fillOpacity={0.08}
          dot={false}
          activeDot={false}
          connectNulls={false}
          isAnimationActive={false}
        />
        {limits ? (
          <Line
            dataKey="limit"
            type="stepAfter"
            stroke="var(--fail)"
            strokeDasharray="4 4"
            strokeOpacity={0.6}
            dot={false}
            activeDot={false}
            connectNulls
            isAnimationActive={false}
          />
        ) : null}
      </ComposedChart>
    </ChartContainer>
  )
}
