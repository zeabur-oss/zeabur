import { Fragment, type ComponentType, type SVGProps } from "react"
import { createPortal } from "react-dom"

import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"

const mac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform)
const cmd = mac ? "⌘" : "Ctrl+"

/** As the keys show them. */
export const keys = {
  open: "↵",
  cut: `${cmd}X`,
  copy: `${cmd}C`,
  paste: `${cmd}V`,
  all: `${cmd}A`,
  undo: `${cmd}Z`,
  rename: "F2",
  delete: mac ? "⌘⌫" : "Delete",
}

export interface Item {
  icon: ComponentType<SVGProps<SVGSVGElement>>
  label: string
  keys?: string
  destructive?: boolean
  run: () => void
}

/** Groups of items with a line between them; an empty group is left out. */
export function Items({ groups }: { groups: Item[][] }) {
  return groups
    .filter((group) => group.length > 0)
    .map((group, index) => (
      <Fragment key={group[0]?.label}>
        {index > 0 ? <MenuSeparator /> : null}
        {group.map((item) => (
          <MenuItem key={item.label} aria-label={item.label} onClick={item.run}>
            <item.icon
              aria-hidden="true"
              className={item.destructive ? "text-fail-strong" : undefined}
            />
            <span className={item.destructive ? "text-fail-strong" : undefined}>{item.label}</span>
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
  /** Where the keyboard goes when it closes; `false` leaves it. */
  focusAfter: () => HTMLElement | null | false
}) {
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
      <MenuContent align={opened.align} finalFocus={focusAfter}>
        <Items groups={opened.groups} />
      </MenuContent>
    </Menu>,
    document.body,
  )
}
