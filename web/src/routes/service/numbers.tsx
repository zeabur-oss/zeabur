// The first block of an Overview: what needs a look, three numbers, and one of them over time.
import { useState, type ReactNode } from "react"

import { Hint } from "@/components/bits"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import type { NumberId } from "@/model/overview-numbers"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

export interface Figure {
  id: NumberId
  label: string
  /** What it was read from, behind an icon. */
  hint?: string
  /** Absent while it loads. */
  value?: ReactNode
  /** One line under the value; `short` where the block is narrow. */
  note?: ReactNode
  short?: ReactNode
  /** `fail`: a fault. `quiet`: there is no value to show. */
  tone?: "fail" | "quiet"
  /** The number over time, for the numbers that have a history. */
  chart?: ReactNode
}

const columns = ["", "grid-cols-1", "grid-cols-2", "grid-cols-3"]

export function NumbersBlock({
  figures,
  shown,
  chartRoom = false,
  children,
}: {
  /** A place without a figure is still loading. Undefined: which numbers there are is not known. */
  figures?: readonly (Figure | undefined)[]
  /** The number whose chart shows until the person selects another. */
  shown?: NumberId
  /** Keep the height of a chart while loading. */
  chartRoom?: boolean
  /** Rows above the numbers. */
  children?: ReactNode
}) {
  const t = useT()
  const [chosen, setChosen] = useState<NumberId | "none">()
  const places = figures ?? [undefined, undefined, undefined]
  const charted = places.filter((figure) => figure?.chart != null)
  const open = charted.find((figure) => figure?.id === (chosen ?? shown))
  const lead = figures?.find((figure) => figure?.id === shown)
  const room = chartRoom && (!figures || (lead !== undefined && lead.value === undefined))
  // With one chart that always shows there is nothing to select.
  const selects = charted.length > 1 || (charted.length === 1 && !shown)
  return (
    // Its numbers stand side by side, which the rows of a `Card` do not.
    // oxlint-disable-next-line ui/no-own-frame
    <section
      aria-label={t("numbers.title")}
      className="@container min-w-0 overflow-hidden rounded-lg border border-border bg-card"
    >
      <div
        role="region"
        aria-label={t("overview.status")}
        aria-live="polite"
        className="divide-y divide-rule border-b border-border empty:hidden"
      >
        {children}
      </div>
      {places.length === 0 ? null : (
        <ul className={cn("grid divide-x divide-border", columns[places.length])}>
          {places.map((figure, i) => (
            <Place
              // A number never changes its place.
              // oxlint-disable-next-line react/no-array-index-key
              key={i}
              figure={figure}
              open={figure !== undefined && figure === open}
              lined={open !== undefined || room}
              onSelect={
                selects && figure?.chart != null
                  ? () => setChosen(figure === open && !shown ? "none" : figure.id)
                  : undefined
              }
            />
          ))}
        </ul>
      )}
      {open ? (
        <div className="px-5 pt-3 pb-3">{open.chart}</div>
      ) : room ? (
        <div className="px-5 pt-3 pb-3">
          <ChartRoom />
        </div>
      ) : null}
    </section>
  )
}

/** As high as a plain chart with its times. */
export const ChartRoom = () => (
  <div className="flex h-45 flex-col justify-end">
    <Skeleton className="h-30 w-full" />
    <div className="h-6" />
  </div>
)

function Place({
  figure,
  open,
  lined,
  onSelect,
}: {
  figure?: Figure
  open: boolean
  /** A chart is under the numbers, and the open one leads into it. */
  lined: boolean
  onSelect?: () => void
}) {
  const failing = figure?.tone === "fail"
  const marked = open || (failing && !lined)
  return (
    <li
      className={cn(
        "relative flex min-w-0 flex-col items-start px-3 py-3 @md:px-5 @md:py-3.5",
        lined && !open && "border-b border-border",
        marked && "before:absolute before:inset-x-0 before:top-0 before:h-0.5",
        failing ? "before:bg-fail" : "before:bg-progress",
      )}
    >
      {figure ? <Shown figure={figure} open={open} onSelect={onSelect} /> : <Loading />}
    </li>
  )
}

const Shown = ({
  figure,
  open,
  onSelect,
}: {
  figure: Figure
  open: boolean
  onSelect?: () => void
}) => (
  <>
    {onSelect ? <Select label={figure.label} open={open} onSelect={onSelect} /> : null}
    <Content figure={figure} strong={open || figure.tone === "fail"} />
  </>
)

/** Under the words, since a hint in them is a button of its own. */
const Select = ({
  label,
  open,
  onSelect,
}: {
  label: string
  open: boolean
  onSelect: () => void
}) => (
  <button
    type="button"
    aria-pressed={open}
    aria-label={label}
    onClick={onSelect}
    className={cn("absolute inset-0 focus-inset", !open && "hover:bg-hover")}
  />
)

function Content({ figure, strong }: { figure: Figure; strong: boolean }) {
  const { label, hint, value, note, short, tone } = figure
  return (
    <>
      <span
        className={cn(
          "pointer-events-none relative flex max-w-full items-center gap-1 text-xs",
          strong ? "font-medium text-main" : "text-secondary",
        )}
      >
        <span className="truncate">{label}</span>
        {hint ? (
          <span className="pointer-events-auto flex">
            <Hint label={hint}>{hint}</Hint>
          </span>
        ) : null}
      </span>
      {value === undefined ? (
        <Skeleton className="my-1 h-5 w-16 max-w-full" />
      ) : (
        <span
          className={cn(
            "pointer-events-none relative max-w-full truncate text-base leading-7 font-semibold tabular-nums @md:text-xl",
            tone === "fail" ? "text-fail-strong" : tone === "quiet" ? "text-tertiary" : "text-main",
          )}
        >
          {value}
        </span>
      )}
      <span className="pointer-events-none relative line-clamp-2 min-h-4 max-w-full text-xs text-secondary tabular-nums">
        {value === undefined ? null : short === undefined ? (
          note
        ) : (
          <>
            <span className="@md:hidden">{short}</span>
            <span className="hidden @md:inline">{note}</span>
          </>
        )}
      </span>
    </>
  )
}

const Loading = () => (
  <>
    <Skeleton className="my-0.5 h-3 w-12" />
    <Skeleton className="my-1 h-5 w-16 max-w-full" />
    <Skeleton className="my-0.5 h-3 w-20 max-w-full" />
  </>
)

/** A row above the numbers: something to know, and where the rest is. */
export function NoticeRow({
  dot,
  action,
  children,
}: {
  dot: ReactNode
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="flex min-w-0 items-center justify-between gap-4 px-5 py-2.5">
      <div className="relative min-w-0 pl-4 text-sm text-main">
        <span className="absolute top-0 left-0 flex h-5 items-center">{dot}</span>
        <span className="font-medium break-words">{children}</span>
      </div>
      {action ? <div className="flex shrink-0 items-center gap-2">{action}</div> : null}
    </div>
  )
}
