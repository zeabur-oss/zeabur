// One measure of a service over time: its current value, the chart with its guides and marks, and
// a legend. Charts on one page share their times, so pointing at one shows the same time in all.
import { lazy, Suspense, useRef, useState, type ReactNode } from "react"

import { useT } from "@/i18n"
import { MarkShape, type TrendProps } from "@/routes/service/trend-mark"

import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

const TrendChart = lazy(() => import("@/routes/service/trend-chart"))

export function TrendCard({
  title,
  figure,
  note,
  children,
}: {
  title: string
  figure?: ReactNode
  note: ReactNode
  children: ReactNode
}) {
  return (
    <Card role="region" title={title} aria-label={title} className="flex min-w-0 flex-col">
      <CardBody className="flex-1">
        <div className="mb-3 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
          {figure === undefined ? null : (
            <span className="type-figure text-main tabular-nums">{figure}</span>
          )}
          <span className="type-meta text-secondary tabular-nums">{note}</span>
        </div>
        {children}
      </CardBody>
    </Card>
  )
}

export function Trend({ pick, ...props }: TrendProps) {
  const t = useT()
  return (
    <>
      <Suspense
        fallback={
          <Skeleton
            className={props.look === "plain" ? "h-45 w-full" : "h-44 w-full"}
            aria-label={t("usage.loadingChart")}
          />
        }
      >
        {pick ? <PickableChart {...props} pick={pick} /> : <TrendChart {...props} />}
      </Suspense>
      {props.legend === false || props.look === "plain" ? null : <Legend {...props} />}
    </>
  )
}

/** A chart whose points open something. Charts show their tooltips together, and only the one
 * pointed at has the hint. A finger shows a point first and opens it with a second tap. */
function PickableChart({ pick, ...props }: TrendProps & Required<Pick<TrendProps, "pick">>) {
  const [pointed, setPointed] = useState(false)
  const last = useRef<{ touch: boolean; at?: number }>({ touch: false })
  return (
    <div
      className="[&_svg]:cursor-pointer"
      onPointerEnter={() => setPointed(true)}
      onPointerLeave={() => setPointed(false)}
      onPointerDown={(event) => {
        last.current.touch = event.pointerType === "touch"
      }}
    >
      <TrendChart
        {...props}
        hint={
          pointed ? (
            <span key="hint" className="block font-normal text-secondary">
              {pick.hint}
            </span>
          ) : null
        }
        onPress={(seconds) => {
          if (seconds === undefined) return
          const at = Number(seconds)
          const { touch, at: before } = last.current
          last.current.at = at
          if (!touch || before === at) pick.open(at)
        }}
      />
    </div>
  )
}

function Legend({ lines, guides, marks }: Omit<TrendProps, "pick">) {
  const t = useT()
  const past = lines.filter((line) => line.past).length
  const kinds = (["oom", "restart"] as const).filter((kind) => marks.some((m) => m.kind === kind))
  return (
    <ul className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 type-meta text-secondary tabular-nums">
      {lines
        .filter((line) => !line.past)
        .map((line) => (
          <li key={line.id} className="flex min-w-0 items-center gap-1.5">
            <Stroke colour={line.colour} />
            <span className="truncate" translate="no" title={line.id}>
              {line.name}
            </span>
          </li>
        ))}
      {past > 0 ? <li>{t("usage.replacedPods", past)}</li> : null}
      {guides.map((guide) => (
        <li key={guide.kind} className="flex items-center gap-1.5">
          {guide.kind === "max" ? (
            <Stroke colour="var(--fail)" dash="6 4" />
          ) : (
            <Stroke colour="var(--muted-foreground)" dash="2 4" />
          )}
          {guide.text}
        </li>
      ))}
      {kinds.map((kind) => (
        <li key={kind} className="flex items-center gap-1.5">
          <svg aria-hidden="true" width="12" height="12">
            <MarkShape kind={kind} x={6} y={6} />
          </svg>
          {t(kind === "oom" ? "usage.markerOom" : "usage.markerRestart")}
        </li>
      ))}
    </ul>
  )
}

function Stroke({ colour, dash }: { colour: string; dash?: string }) {
  return (
    <svg aria-hidden="true" width="16" height="2" className="shrink-0">
      <line x1="0" x2="16" y1="1" y2="1" stroke={colour} strokeWidth="2" strokeDasharray={dash} />
    </svg>
  )
}
