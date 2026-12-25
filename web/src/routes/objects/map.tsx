// The objects of a service as boxes: the path of a request on top, what the service uses under it,
// and a line for each relation. Where there is no room for four columns, two lists.
import { Link } from "@tanstack/react-router"
import { useCallback, useState, type ReactNode } from "react"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { headOf, pathOf, routed, type Bounds } from "@/model/map-lines"
import type { Box, ObjectMap } from "@/model/object-map"
import { kindLine, type BoxView } from "@/routes/objects/box-words"

const COLUMNS = 4

export function ObjectMapView({
  map,
  viewOf,
  root,
}: {
  map: ObjectMap
  viewOf: (box: Box) => BoxView
  /** The name of what the map is of. */
  root: string
}) {
  const t = useT()
  const path = map.path.map((column) => column.map(viewOf))
  const uses = map.uses.map(viewOf)
  const all = [...path.flat(), ...uses]
  const { ref, boxes } = useLaidOut()
  /** The box pointed at, whose lines stand out. */
  const [active, setActive] = useState<string>()
  const card = (view: BoxView, row: number) => (
    <BoxCard
      key={view.id}
      view={view}
      kind={kindLine(view, all)}
      row={row}
      onActive={(on) => setActive(on ? view.id : undefined)}
    />
  )
  return (
    <div className="@container">
      <div className="hidden rounded-lg border border-v2-border bg-card p-6 @3xl:block">
        <div ref={ref} className="relative flex flex-col gap-14">
          <Lines boxes={boxes} lines={map.lines} active={active} />
          <div className="grid grid-cols-4 items-start gap-x-10">
            {path.map((column, i) => (
              <div key={column[0]?.id ?? i} className="flex min-w-0 flex-col gap-4">
                {column.map((view) => card(view, 0))}
              </div>
            ))}
          </div>
          {uses.length === 0 ? null : (
            <div className="grid grid-cols-4 gap-x-10 gap-y-14">
              {uses.map((view, i) => card(view, 1 + Math.floor(i / COLUMNS)))}
            </div>
          )}
        </div>
      </div>
      <div className="flex flex-col gap-6 @3xl:hidden">
        <BoxList id="map-path" title={t("objects.path")} views={path.flat()} all={all} />
        {uses.length === 0 ? null : (
          <BoxList id="map-uses" title={t("objects.uses", root)} views={uses} all={all} />
        )}
      </div>
    </div>
  )
}

/** Where each box stands in the element that `ref` is given to, again whenever a size changes. */
function useLaidOut() {
  const [boxes, setBoxes] = useState<Bounds[]>([])
  const ref = useCallback((host: HTMLDivElement | null) => {
    if (!host) return
    const measure = () => {
      const origin = host.getBoundingClientRect()
      const found = [...host.querySelectorAll<HTMLElement>("[data-box]")].map((element) => {
        const rect = element.getBoundingClientRect()
        return {
          id: element.dataset.box ?? "",
          row: Number(element.dataset.row),
          left: rect.left - origin.left,
          right: rect.right - origin.left,
          top: rect.top - origin.top,
          bottom: rect.bottom - origin.top,
        }
      })
      setBoxes(found)
    }
    const sizes = new ResizeObserver(measure)
    sizes.observe(host)
    const contents = new MutationObserver(measure)
    contents.observe(host, { childList: true, subtree: true, characterData: true })
    return () => {
      sizes.disconnect()
      contents.disconnect()
    }
  }, [])
  return { ref, boxes }
}

function Lines({
  boxes,
  lines,
  active,
}: {
  boxes: Bounds[]
  lines: ObjectMap["lines"]
  active?: string
}) {
  const drawn = routed(boxes, lines)
  const isActive = (line: { from: string; to: string }) =>
    line.from === active || line.to === active
  const paths = (which: typeof drawn) =>
    which.map((line) => (
      <path key={`${line.from} ${line.to}`} d={pathOf(line.points) + headOf(line.points)} />
    ))
  return (
    <svg
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 size-full overflow-visible stroke-foreground"
      fill="none"
      strokeWidth="1.25"
    >
      {/* As a group, so that lines one over the other are not darker. */}
      <g className={active ? "opacity-15" : "opacity-30"}>
        {paths(drawn.filter((line) => !isActive(line)))}
      </g>
      <g>{paths(drawn.filter(isActive))}</g>
    </svg>
  )
}

const borders: Record<BoxView["border"], string> = {
  solid: "border-v2-border",
  dashed: "border-dashed border-foreground/25",
  none: "border-dashed border-warn/60",
}

function BoxCard({
  view,
  kind,
  row,
  onActive,
}: {
  view: BoxView
  kind: string
  row: number
  onActive: (on: boolean) => void
}) {
  const className = cn(
    "flex min-w-0 flex-col gap-1 rounded-lg border bg-card px-4 py-3",
    // Side by side in a row of their own, the boxes of the path are of one height.
    row === 0 && "min-h-26",
    borders[view.border],
  )
  const props = {
    "data-box": view.id,
    "data-row": row,
    onPointerEnter: () => onActive(true),
    onPointerLeave: () => onActive(false),
    onFocus: () => onActive(true),
    onBlur: () => onActive(false),
  }
  const inside = (
    <>
      <span className="flex items-start gap-2">
        <span className="min-w-0 flex-1 text-sm font-medium wrap-anywhere text-main">
          {view.title}
        </span>
        {view.health ? <StatusDot health={view.health} className="mt-1.5" /> : null}
      </span>
      <span className="truncate font-mono text-xs text-secondary" translate="no" title={kind}>
        {kind}
      </span>
      <Why view={view} />
    </>
  )
  return view.link ? (
    <Link {...view.link} {...props} className={cn(className, "hover:bg-v2-surface-hover")}>
      {inside}
    </Link>
  ) : (
    <div {...props} className={className}>
      {inside}
    </div>
  )
}

const Why = ({ view }: { view: BoxView }) => (
  <span className={cn("text-xs", view.border === "none" ? "text-warn-strong" : "text-secondary")}>
    {view.why}
  </span>
)

function BoxList({
  id,
  title,
  views,
  all,
}: {
  id: string
  title: string
  views: BoxView[]
  all: BoxView[]
}) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-2">
      <h2 id={id} className="text-sm font-medium text-main">
        {title}
      </h2>
      <ul className="flex flex-col divide-y divide-v2-border overflow-hidden rounded-lg border border-v2-border bg-card">
        {views.map((view) => (
          <li key={view.id}>
            <ListRow view={view} kind={kindLine(view, all)} />
          </li>
        ))}
      </ul>
    </section>
  )
}

function ListRow({ view, kind }: { view: BoxView; kind: string }) {
  const inside: ReactNode = (
    <>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-sm font-medium wrap-anywhere text-main">{view.title}</span>
        <span className="font-mono text-xs wrap-anywhere text-secondary" translate="no">
          {kind}
        </span>
        <Why view={view} />
      </span>
      {view.health ? <StatusDot health={view.health} /> : null}
    </>
  )
  const row = "flex items-center gap-3 px-4 py-3"
  return view.link ? (
    <Link {...view.link} className={cn(row, "focus-inset hover:bg-v2-surface-hover")}>
      {inside}
    </Link>
  ) : (
    <div className={row}>{inside}</div>
  )
}
