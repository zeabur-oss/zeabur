// The ChartConfig carries labels only: shadcn's ChartStyle would write a <style> through
// `dangerouslySetInnerHTML`, which Trusted Types refuses.
import type { ReactNode } from "react"
import {
  Area,
  CartesianGrid,
  ComposedChart,
  Line,
  ReferenceArea,
  ReferenceDot,
  ReferenceLine,
  XAxis,
  YAxis,
  type DotItemDotProps,
  type SyncMethod,
} from "recharts"

import { useI18n } from "@/i18n"
import { capitalized, formatDayTime } from "@/lib/format"
import { cn } from "@/lib/utils"
import {
  MarkShape,
  sideOf,
  type ChartProps,
  type TrendGuide,
  type TrendLine,
  type TrendMark,
  type TrendMoment,
  type TrendSpan,
} from "@/components/numbers/trend-mark"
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

function useTimeFormats(times: number[]) {
  const span = (times.at(-1) ?? 0) - (times[0] ?? 0)
  const { locale, timeZone } = useI18n()
  const time = { hour: "2-digit", minute: "2-digit", hour12: false, timeZone } as const
  const axis = new Intl.DateTimeFormat(
    locale,
    span > 86_400 ? { month: "numeric", day: "numeric", timeZone } : time,
  )
  const full = new Intl.DateTimeFormat(locale, { month: "short", day: "numeric", ...time })
  return {
    days: span > 86_400,
    axis: (seconds: number) => axis.format(new Date(seconds * 1000)),
    full: (seconds: number) => full.format(new Date(seconds * 1000)),
  }
}

/** The edge keeps an outage of a few minutes visible in a week. */
const spanLook = {
  down: { fill: "var(--fail)", fillOpacity: 0.12, stroke: "var(--fail)", strokeOpacity: 0.6 },
  unchecked: { fill: "var(--muted-foreground)", fillOpacity: 0.12 },
}

const guideLook = {
  max: { stroke: "var(--fail)", strokeDasharray: "6 4" },
  reserved: { stroke: "var(--muted-foreground)", strokeDasharray: "2 4" },
}

/** The labels start at the edge of the card; the highest carries the unit. */
const edgeAxis = (labels: Map<number, string>) => ({
  width: roomFor([...labels.values()]),
  tick: ({ y, payload }: { y: number | string; payload: { value: number } }) => (
    <text x={0} y={y} dy="0.32em" className="fill-muted-foreground">
      {labels.get(payload.value)}
    </text>
  ),
})

/** The width of the longest label and the space after it. */
const roomFor = (labels: string[]) =>
  12 +
  Math.max(
    ...labels.map((label) =>
      [...label].reduce((sum, letter) => sum + (/\p{Script=Han}/u.test(letter) ? 12 : 7), 0),
    ),
  )

/** The highest, the middle and no more: zero is the floor. */
const edgeLabels = (top: number, tick: Format, topTick: Format) =>
  new Map([
    [top / 2, tick(top / 2)],
    [top, topTick(top)],
  ])

type Format = (value: number) => string

const areaUnder = (line: TrendLine, j: number) => (
  <Area
    key={line.id}
    dataKey={key(j)}
    type="linear"
    stroke="none"
    fill={line.colour}
    fillOpacity={0.08}
    tooltipType="none"
    activeDot={false}
    isAnimationActive={false}
  />
)

const plainLook = {
  height: "h-40",
  margin: { top: 28, right: 0, bottom: 4, left: 0 },
  area: areaUnder,
}
const fullLook = {
  height: "h-44",
  margin: { top: 12, right: 8, bottom: 0, left: 0 },
  area: () => null,
}

export default function TrendChart(props: ChartProps) {
  if (props.look !== "plain") return <Chart {...props} />
  const { times, moments = [], tick, topTick = tick } = props
  const span = { from: times[0] ?? 0, to: times.at(-1) ?? 1 }
  const labels = edgeLabels(axisTopOf(props), tick, topTick)
  const { width } = edgeAxis(labels)
  return (
    <div className="relative" style={{ "--axis": `${width}px` }}>
      <Chart {...props} />
      <div className="pointer-events-none absolute inset-y-0 right-0 left-(--axis)">
        <div className="relative h-40">
          <Moments span={span} moments={moments} />
        </div>
      </div>
      <div className="ml-(--axis)">
        <Times span={span} />
      </div>
    </div>
  )
}

/** Dates stand where a day begins, so that none is named twice. */
function daysOf(times: number[], name: (seconds: number) => string) {
  const names = times.map(name)
  return times.filter((_, i) => i > 0 && names[i] !== names[i - 1])
}

const timeOf = (
  payload: readonly { payload?: { time?: unknown } }[],
  full: (at: number) => string,
) => {
  const at = payload[0]?.payload?.time
  return typeof at === "number" ? full(at) : ""
}

/** What is said of the span at `time`, also of one between two steps. */
const saidAt = (times: number[], spans: TrendSpan[]) => {
  const half = ((times[1] ?? 0) - (times[0] ?? 0)) / 2
  return (time: number) =>
    spans.find((span) => span.from <= time + half && span.to >= time - half)?.text
}

/** Without a value there is no tooltip, so the times of a span have one that is not drawn. */
const pointedSpan = (
  <Line
    dataKey="inSpan"
    stroke="none"
    dot={false}
    activeDot={false}
    tooltipType="none"
    isAnimationActive={false}
  />
)

const Said = ({ text }: { text?: unknown }) =>
  typeof text === "string" ? <span className="block font-normal">{text}</span> : null

function rowsOf(times: number[], lines: TrendLine[], spans: TrendSpan[]) {
  const said = saidAt(times, spans)
  return times.map((time, i) => ({
    time,
    said: said(time),
    inSpan: said(time) === undefined ? null : 0,
    ...Object.fromEntries(lines.map((line, j) => [key(j), line.values[i] ?? null])),
  }))
}

/** The highest value on the axis. */
function topOf(lines: TrendLine[], guides: TrendGuide[], unit: number) {
  const values = [...lines.flatMap((line) => line.values), ...guides.map((g) => g.value)]
  return niceCeil(values.reduce<number>((a, b) => Math.max(a, b ?? 0), 0) * 1.05, unit)
}

const axisTopOf = ({ lines, guides, unit, most = Infinity }: ChartProps) =>
  Math.min(topOf(lines, guides, unit), most)

const TipRow = ({ name, value }: { name: ReactNode; value: string }) => (
  <span className="flex w-full items-center justify-between gap-4">
    <span className="font-mono text-muted-foreground" translate="no">
      {name}
    </span>
    <span className="font-mono tabular-nums">{value}</span>
  </span>
)

const markShape =
  (kind: TrendMark["kind"]) =>
  ({ cx = 0, cy = 0 }: { cx?: number; cy?: number }) => <MarkShape kind={kind} x={cx} y={cy} />

const stretch = ({ kind, from, to }: TrendSpan) => (
  <ReferenceArea
    key={`${kind}@${from}`}
    x1={from}
    x2={to}
    {...spanLook[kind]}
    ifOverflow="hidden"
  />
)

const guideLine = (g: TrendGuide) => (
  <ReferenceLine key={g.kind} y={g.value} {...guideLook[g.kind]} ifOverflow="extendDomain" />
)

const lineOf = (line: TrendLine, j: number) => (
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
)

const markDot = (mark: TrendMark) => (
  <ReferenceDot
    key={`${mark.id}@${mark.at}`}
    x={mark.at}
    y={0}
    r={5}
    shape={markShape(mark.kind)}
    ifOverflow="visible"
  />
)

function Chart(props: ChartProps) {
  const { times, lines, guides, marks, spans = [], format, tick, look, label } = props
  const { topTick = tick, hint, onPress } = props
  const plain = look === "plain"
  const { height, margin, area } = plain ? plainLook : fullLook
  const time = useTimeFormats(times)
  const config: ChartConfig = Object.fromEntries(
    lines.map((line, j) => [key(j), { label: line.name }]),
  )
  const ticks = time.days ? daysOf(times, time.axis) : undefined
  const press =
    onPress && (({ activeLabel }: { activeLabel?: string | number }) => onPress(activeLabel))
  const axisTop = axisTopOf(props)
  return (
    <ChartContainer config={config} className={cn("aspect-auto w-full", height)} aria-label={label}>
      <ComposedChart
        data={rowsOf(times, lines, spans)}
        syncId="usage"
        syncMethod={closest}
        accessibilityLayer
        onClick={press}
        margin={margin}
      >
        <CartesianGrid vertical={false} />
        <XAxis
          dataKey="time"
          type="number"
          scale="time"
          domain={["dataMin", "dataMax"]}
          ticks={ticks}
          tickFormatter={time.axis}
          tickLine={false}
          axisLine={false}
          minTickGap={32}
          hide={plain}
        />
        <YAxis
          domain={[0, axisTop]}
          ticks={[0, axisTop / 2, axisTop]}
          tickFormatter={tick}
          tickLine={false}
          axisLine={false}
          width={64}
          {...(plain && edgeAxis(edgeLabels(axisTop, tick, topTick)))}
        />
        {spans.map(stretch)}
        {guides.map(guideLine)}
        <ChartTooltip
          cursor
          isAnimationActive={false}
          content={
            <ChartTooltipContent
              labelFormatter={(_, payload) => [
                timeOf(payload, time.full),
                <Said key="said" text={payload[0]?.payload?.said} />,
                hint,
              ]}
              formatter={(value, name) => (
                <TipRow name={config[String(name)]?.label} value={format(Number(value))} />
              )}
            />
          }
        />
        {spans.some((span) => span.text) ? pointedSpan : null}
        {lines.map(area)}
        {lines.map(lineOf)}
        {marks.map(markDot)}
      </ComposedChart>
    </ChartContainer>
  )
}

interface Span {
  from: number
  to: number
}

const percent = (share: number) => `${(share * 100).toFixed(2)}%`

function Moments({ span, moments }: { span: Span; moments: TrendMoment[] }) {
  const placed = moments
    .map((moment) => ({ ...moment, x: (moment.at - span.from) / (span.to - span.from) }))
    .filter(({ x }) => x >= 0 && x <= 1)
    .toSorted((a, b) => a.x - b.x)
  return (
    <ul className="pointer-events-none">
      {placed.map(({ id, x, text, short }, i) => {
        const side = sideOf(x, placed[i - 1]?.x, placed[i + 1]?.x)
        return (
          <li
            key={id}
            className="absolute top-2 bottom-1 left-(--x) border-l border-dashed border-current text-secondary"
            style={{ "--x": percent(x) }}
          >
            <span
              className={cn(
                "absolute -top-1 text-xs font-medium whitespace-nowrap text-main",
                side === "right" && "left-1.5",
                side === "left" && "right-1.5",
                !side && "sr-only",
              )}
            >
              <span className="@md:hidden">{short}</span>
              <span className="hidden @md:inline">{text}</span>
            </span>
            <span
              aria-hidden="true"
              className="absolute bottom-0 -left-px size-2 -translate-x-1/2 translate-y-1/2 rounded-full border border-current bg-card"
            />
          </li>
        )
      })}
    </ul>
  )
}

/** The times at each quarter; the last is now. */
function Times({ span }: { span: Span }) {
  const { t, locale, timeZone } = useI18n()
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
    timeZone,
  })
  const at = (share: number) => new Date((span.from + (span.to - span.from) * share) * 1000)
  const days = span.to - span.from > 7_200
  return (
    <p className="relative h-5 text-xs text-tertiary tabular-nums">
      <span className="absolute left-0">
        {days ? capitalized(formatDayTime(at(0).toISOString(), locale)) : clock.format(at(0))}
      </span>
      {[0.25, 0.5, 0.75].map((share) => (
        <span
          key={share}
          className={cn(
            "absolute left-(--x) -translate-x-1/2",
            share !== 0.5 && "hidden @md:block",
          )}
          style={{ "--x": percent(share) }}
        >
          {clock.format(at(share))}
        </span>
      ))}
      <span className="absolute right-0">{t("recent.now")}</span>
    </p>
  )
}
