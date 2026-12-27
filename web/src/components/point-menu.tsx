import {
  Fragment,
  useEffect,
  useRef,
  useState,
  type PointerEvent,
  type TouchEvent,
  type MouseEvent,
  type ComponentType,
  type SVGProps,
} from "react"
import { createPortal } from "react-dom"

import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"

export interface Item {
  icon: ComponentType<SVGProps<SVGSVGElement>>
  label: string
  reason?: string
  keys?: string
  destructive?: boolean
  /** It opens a field that takes the keyboard. */
  takesFocus?: boolean
  run: (event: MouseEvent) => void
}

/** Groups of items with a line between them; an empty group is left out. */
export function Items({ groups, onChoose }: { groups: Item[][]; onChoose?: (item: Item) => void }) {
  return groups
    .filter((group) => group.length > 0)
    .map((group, index) => (
      <Fragment key={group[0]?.label}>
        {index > 0 ? <MenuSeparator /> : null}
        {group.map((item) => (
          <MenuItem
            key={item.label}
            disabled={!!item.reason}
            aria-label={item.label}
            aria-description={item.reason}
            onClick={(event) => {
              onChoose?.(item)
              item.run(event)
            }}
          >
            <item.icon
              aria-hidden="true"
              className={item.destructive ? "text-fail-strong" : undefined}
            />
            <span className={item.destructive ? "text-fail-strong" : undefined}>
              {item.label}
              {item.reason ? (
                <span className="block max-w-56 type-meta whitespace-normal">{item.reason}</span>
              ) : null}
            </span>
            {item.keys ? (
              <span
                aria-hidden="true"
                className="ml-auto pl-6 text-xs text-tertiary pointer-coarse:hidden"
              >
                {item.keys}
              </span>
            ) : null}
          </MenuItem>
        ))}
      </Fragment>
    ))
}

export interface Opened {
  x: number
  y: number
  align: "start" | "end"
  groups: Item[][]
}

/** The menu of what was right-clicked, pressed long, or whose button was pressed. */
export function PointMenu({
  opened,
  onClose,
  focusAfter,
}: {
  opened: Opened | undefined
  onClose: () => void
  /** Where the keyboard goes when it closes, unless the chosen item takes it. */
  focusAfter: () => HTMLElement | null
}) {
  /** The opening whose chosen item took the keyboard. */
  const taken = useRef<Opened>(undefined)
  if (!opened) return null
  // In the body: a container query makes its own box the origin of a fixed place.
  return createPortal(
    <Menu
      key={`${opened.x} ${opened.y}`}
      open
      onOpenChange={(open) => {
        if (!open) onClose()
      }}
    >
      <MenuTrigger
        render={<span style={{ "--x": `${opened.x}px`, "--y": `${opened.y}px` }} />}
        nativeButton={false}
        tabIndex={-1}
        aria-hidden="true"
        className="pointer-events-none fixed top-(--y) left-(--x)"
      />
      <MenuContent
        align={opened.align}
        finalFocus={() => (taken.current === opened ? false : focusAfter())}
      >
        <Items
          groups={opened.groups}
          onChoose={(item) => {
            if (item.takesFocus) taken.current = opened
          }}
        />
      </MenuContent>
    </Menu>,
    document.body,
  )
}
export interface Point {
  x: number
  y: number
}

const LONG_PRESS = 500
/** How many pixels a finger held still may drift. */
const DRIFT = 10

/** A finger held still on a row opens its menu, where the browser sends no `contextmenu`. */
export function useLongPress(open: (point: Point) => void) {
  const [press] = useState<{
    timer?: ReturnType<typeof setTimeout>
    from: Point
    opened: boolean
  }>(() => ({ from: { x: 0, y: 0 }, opened: false }))
  const stop = () => clearTimeout(press.timer)
  useEffect(() => () => clearTimeout(press.timer), [press])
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

export function contextPoint(event: MouseEvent) {
  event.preventDefault()
  event.stopPropagation()
  return { x: event.clientX, y: event.clientY }
}
