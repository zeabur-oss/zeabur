// One measure of a service over time: its current value, the chart with its guides and marks, and
// a legend. Charts on one page share their times, so pointing at one shows the same time in all.
import { lazy, Suspense, type ReactNode } from "react"

import { useT } from "@/i18n"
import { MarkShape, type TrendProps } from "@/routes/service/trend-mark"
import { Container } from "@zeabur-oss/design-system/components/container"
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
  note: string
  children: ReactNode
}) {
  return (
    <Container
      title={title}
      aria-label={title}
      className="flex min-w-0 flex-col"
      contentClassName="flex-1"
    >
      <div className="mb-3 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        {figure === undefined ? null : (
          <span className="type-figure text-main tabular-nums">{figure}</span>
        )}
        <span className="type-meta text-secondary tabular-nums">{note}</span>
      </div>
      {children}
    </Container>
  )
}

export function Trend(props: TrendProps) {
  const t = useT()
  return (
    <>
      <Suspense
        fallback={<Skeleton className="h-44 w-full" aria-label={t("usage.loadingChart")} />}
      >
        <TrendChart {...props} />
      </Suspense>
      {props.legend === false ? null : <Legend {...props} />}
    </>
  )
}

function Legend({ lines, guides, marks }: TrendProps) {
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
