import {
  useState,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  type TouchEvent,
} from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpIcon from "~icons/ph/caret-up"
import DotsIcon from "~icons/ph/dots-three"

import type { Listed } from "@/api/file-pages"
import { badName, idOf, stemOf, type Column, type Order } from "@/components/files/entries"
import { EntryIcon } from "@/components/files/icons"
import type { FileSource } from "@/components/files/source"
import type { View } from "@/components/files/toolbar"
import { useSize } from "@/components/files/uploads"
import type { Dropping } from "@/components/files/use-dropping"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import { parentOf } from "@/api/paths"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"

export interface Point {
  x: number
  y: number
}

/** What the rows of both views need. */
export interface RowsProps {
  source: FileSource
  /** The element ids of the rows start with it. */
  id: string
  /** The folder on screen; a search result from another one says where it is. */
  folder: string
  rows: Listed[]
  selected: string[]
  /** The entries cut, which are drawn faint until they are pasted. */
  cut: string[]
  /** The entry whose name is being typed. */
  naming?: string
  dropping: Dropping
  onChoose: (entry: Listed, event: MouseEvent) => void
  onOpen: (entry: Listed) => void
  /** Opens the entry's menu, from its button when `align` is `end`. */
  onMenu: (entry: Listed, point: Point, align?: "end") => void
  /** Nothing when the typing is given up; resolves to why the name cannot be. */
  /** Without a name when the person gives up. */
  onNamed: (entry: Listed, name: string | undefined) => Promise<"taken" | undefined>
}

const LONG_PRESS = 500
/** How many pixels a finger held still may drift. */
const DRIFT = 10

/** A finger held still on a row opens its menu, where the browser sends no `contextmenu`. */
function useLongPress(open: (point: Point) => void) {
  const [press] = useState<{
    timer?: ReturnType<typeof setTimeout>
    from: Point
    opened: boolean
  }>(() => ({ from: { x: 0, y: 0 }, opened: false }))
  const stop = () => clearTimeout(press.timer)
  return {
    /** The click that ends a long press is not a tap. */
    ended: () => press.opened,
    handlers: {
      onPointerDown: (event: PointerEvent) => {
        press.opened = false
        if (event.pointerType !== "touch") return
        const point = { x: event.clientX, y: event.clientY }
        press.from = point
        press.timer = setTimeout(() => {
          press.opened = true
          open(point)
        }, LONG_PRESS)
      },
      onPointerMove: (event: PointerEvent) => {
        const { x, y } = press.from
        if (Math.hypot(event.clientX - x, event.clientY - y) > DRIFT) stop()
      },
      onPointerUp: stop,
      onPointerCancel: stop,
      // The mouse events made up for the lifted finger would be a press outside the menu.
      onTouchEnd: (event: TouchEvent) => {
        if (press.opened) event.preventDefault()
      },
    },
  }
}

function useRow(props: RowsProps, entry: Listed, index: number) {
  const { source, dropping, naming, selected } = props
  const press = useLongPress((point) => props.onMenu(entry, point))
  const chosen = selected.includes(idOf(entry))
  const typing = naming === idOf(entry)
  const canMove = !typing && source.allows(entry).has("move")
  const dragged = chosen ? props.rows.filter((r) => selected.includes(idOf(r))) : [entry]
  const over = dropping.over === entry.path
  return {
    typing,
    tone: cn(
      over
        ? "bg-(--brand-soft) ring-1 ring-(--violet-accent) ring-inset"
        : chosen
          ? "bg-(--brand-soft)"
          : "hover:bg-hover",
      props.cut.includes(idOf(entry)) && "opacity-50",
    ),
    handlers: {
      ...press.handlers,
      ...(canMove ? dropping.from(dragged.filter((e) => source.allows(e).has("move"))) : undefined),
      ...(entry.folder && entry.opens ? dropping.onto(entry.path) : undefined),
      id: `${props.id}-${index}`,
      role: "row",
      "aria-selected": chosen,
      "aria-label": entry.name,
      onClick: (event: MouseEvent) => {
        event.stopPropagation()
        if (typing || press.ended()) return
        const { nativeEvent } = event
        // A finger opens what it taps.
        if ("pointerType" in nativeEvent && nativeEvent.pointerType === "touch") props.onOpen(entry)
        else props.onChoose(entry, event)
      },
      onDoubleClick: () => {
        if (!typing) props.onOpen(entry)
      },
      onContextMenu: (event: MouseEvent) => {
        event.preventDefault()
        event.stopPropagation()
        if (!typing) props.onMenu(entry, { x: event.clientX, y: event.clientY })
      },
    },
  }
}

function Name({ props, entry, wrap }: { props: RowsProps; entry: Listed; wrap?: boolean }) {
  if (props.naming === idOf(entry))
    return <NameBox entry={entry} onNamed={(name) => props.onNamed(entry, name)} />
  return (
    <span className={wrap ? "line-clamp-2 wrap-anywhere" : "truncate"} translate="no">
      {entry.name}
    </span>
  )
}

/** The name in place, with the part before the extension selected. */
function NameBox({
  entry,
  onNamed,
}: {
  entry: Listed
  onNamed: (name: string | undefined) => Promise<"taken" | undefined>
}) {
  const t = useT()
  const [text, setText] = useState(entry.name)
  const [wrong, setWrong] = useState<"slash" | "reserved" | "taken">()
  const [field] = useState<{ over: boolean }>(() => ({ over: false }))
  const finish = async (name: string | undefined) => {
    if (field.over) return
    const wanted = name?.trim()
    const bad = wanted ? badName(wanted) : undefined
    if (bad) return setWrong(bad)
    field.over = true
    const taken = await onNamed(wanted === "" ? entry.name : wanted)
    if (!taken) return
    field.over = false
    setWrong(taken)
  }
  return (
    <span
      role="presentation"
      className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 text-left"
      onClick={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
    >
      <Input
        ref={(input) => input?.focus()}
        // Not in the ref, which React may attach again after each key.
        onFocus={(event) =>
          event.currentTarget.setSelectionRange(0, stemOf(entry.name, entry.folder).length)
        }
        mono
        aria-label={t("files.newName")}
        aria-invalid={wrong ? true : undefined}
        spellCheck={false}
        autoCapitalize="none"
        value={text}
        onChange={(event) => {
          setText(event.target.value)
          setWrong(undefined)
        }}
        onBlur={() => void finish(wrong ? undefined : text)}
        onKeyDown={(event) => {
          event.stopPropagation()
          if (event.nativeEvent.isComposing) return
          if (event.key === "Enter") void finish(text)
          if (event.key === "Escape") void finish(undefined)
        }}
        className="w-full max-w-72"
      />
      {wrong ? (
        <span role="alert" className="text-xs text-fail-strong">
          {t(`files.badName.${wrong}`)}
        </span>
      ) : null}
    </span>
  )
}

function MoreButton({ props, entry }: { props: RowsProps; entry: Listed }) {
  const t = useT()
  return (
    <span className="opacity-0 group-hover:opacity-100 focus-within:opacity-100 pointer-coarse:opacity-100">
      <Button
        variant="ghost"
        icon
        tabIndex={-1}
        aria-haspopup="menu"
        aria-label={t("files.actionsFor", entry.name)}
        onDoubleClick={(event) => event.stopPropagation()}
        onClick={(event) => {
          event.stopPropagation()
          const box = event.currentTarget.getBoundingClientRect()
          props.onMenu(entry, { x: box.right, y: box.bottom }, "end")
        }}
      >
        <DotsIcon aria-hidden="true" />
      </Button>
    </span>
  )
}

function Head({
  by,
  order,
  className,
  children,
  onOrder,
}: {
  by: Column
  order: Order
  className?: string
  children: ReactNode
  onOrder: (order: Order) => void
}) {
  const on = order.by === by
  const Caret = order.down ? CaretDownIcon : CaretUpIcon
  return (
    <span
      role="columnheader"
      aria-sort={on ? (order.down ? "descending" : "ascending") : "none"}
      className={className}
    >
      <button
        type="button"
        onClick={() => onOrder({ by, down: on && !order.down })}
        className={cn(
          "inline-flex h-control items-center gap-1 hover:text-main",
          on && "text-main",
        )}
      >
        {children}
        {on ? <Caret aria-hidden="true" className="size-3" /> : null}
      </button>
    </span>
  )
}

function FileRow({ props, entry, index }: { props: RowsProps; entry: Listed; index: number }) {
  const t = useT()
  const { locale } = useI18n()
  const size = useSize()
  const { typing, tone, handlers } = useRow(props, entry, index)
  const mark = props.source.mark(entry.path)
  const parent = parentOf(entry.path)
  return (
    <div
      {...handlers}
      className={cn(
        "group flex min-h-9 items-center gap-4 rounded-md px-2.5 text-sm text-main",
        tone,
      )}
    >
      <span role="gridcell" className="flex min-w-0 flex-1 items-center gap-2.5">
        <EntryIcon name={entry.name} folder={entry.folder} link={entry.link} mark={mark} />
        <Name props={props} entry={entry} />
        {mark && !typing ? (
          <span className="shrink-0 text-xs text-secondary">{t(`files.mark.${mark}`)}</span>
        ) : null}
        {parent === props.folder ? null : (
          <span className="truncate type-mono text-tertiary" translate="no">
            {parent}
          </span>
        )}
      </span>
      <span role="gridcell" className="hidden w-24 shrink-0 text-xs text-secondary @lg:block">
        {entry.modified ? (
          <time dateTime={entry.modified} title={formatTime(entry.modified, locale)}>
            {formatAgo(entry.modified, locale)}
          </time>
        ) : null}
      </span>
      <span
        role="gridcell"
        className="w-16 shrink-0 text-right text-xs text-secondary tabular-nums"
      >
        {entry.size === undefined ? null : size(entry.size)}
      </span>
      <span role="gridcell" className="-mr-1 w-control shrink-0">
        <MoreButton props={props} entry={entry} />
      </span>
    </div>
  )
}

function Tile({ props, entry, index }: { props: RowsProps; entry: Listed; index: number }) {
  const t = useT()
  const size = useSize()
  const { typing, tone, handlers } = useRow(props, entry, index)
  const mark = props.source.mark(entry.path)
  const under = mark
    ? t(`files.mark.${mark}`)
    : entry.size === undefined
      ? undefined
      : size(entry.size)
  return (
    <div
      {...handlers}
      className={cn(
        "group relative flex flex-col items-center gap-1.5 rounded-lg px-2 pt-3 pb-2 text-center text-sm text-main",
        tone,
      )}
    >
      <EntryIcon large name={entry.name} folder={entry.folder} link={entry.link} mark={mark} />
      <span
        role="gridcell"
        className="flex min-h-9 w-full min-w-0 flex-col items-center leading-tight"
      >
        <Name props={props} entry={entry} wrap />
        {typing || !under ? null : <span className="mt-0.5 text-xs text-secondary">{under}</span>}
      </span>
      <span role="gridcell" className="absolute top-1 right-1">
        <MoreButton props={props} entry={entry} />
      </span>
    </div>
  )
}

export function Rows({
  view,
  order,
  onOrder,
  ...props
}: RowsProps & { view: View; order: Order; onOrder: (order: Order) => void }) {
  const t = useT()
  if (view === "icons")
    return (
      <div role="rowgroup" className="grid grid-cols-tiles gap-1 p-3">
        {props.rows.map((entry, index) => (
          <Tile key={idOf(entry)} props={props} entry={entry} index={index} />
        ))}
      </div>
    )
  return (
    <>
      <div
        role="row"
        className="sticky top-0 z-1 flex items-center gap-4 border-b border-rule bg-card px-4 text-xs text-secondary"
      >
        <Head by="name" order={order} onOrder={onOrder} className="min-w-0 flex-1">
          {t("files.name")}
        </Head>
        <Head
          by="modified"
          order={order}
          onOrder={onOrder}
          className="hidden w-24 shrink-0 @lg:block"
        >
          {t("files.modified")}
        </Head>
        <Head by="size" order={order} onOrder={onOrder} className="w-16 shrink-0 text-right">
          {t("files.size")}
        </Head>
        <span role="columnheader" className="-mr-1 w-control shrink-0">
          <span className="sr-only">{t("files.actions")}</span>
        </span>
      </div>
      <div role="rowgroup" className="flex flex-col p-1.5">
        {props.rows.map((entry, index) => (
          <FileRow key={idOf(entry)} props={props} entry={entry} index={index} />
        ))}
      </div>
    </>
  )
}
