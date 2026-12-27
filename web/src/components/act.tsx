import type { ComponentProps } from "react"

import { GatedMenuItem, GateTip, type Gate } from "@/components/gate"
import type { Icon } from "@/lib/icon"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** An action that a button and a menu item can both offer. */
export interface Act {
  label: string
  icon?: Icon
  /** Its icon as a menu item, where its button has none. */
  itemIcon?: Icon
  gate: Gate
  /** Why it can't be done now, although the person may do it. */
  blocked?: string
  /** What it depends on is still being read. */
  waits?: boolean
  run: () => void
}

/** For a bar, which leaves out what the person has no right to do. */
export const allowed = (act?: Act) => (act?.gate.open ? act : undefined)

export function ActButton({
  act: { label, icon: ActIcon, gate, blocked, waits, run },
  iconOnly = false,
  name,
  className,
  ...look
}: Pick<ComponentProps<typeof Button>, "variant"> & {
  act: Act
  iconOnly?: boolean
  /** Named to a screen reader, where a page has several of these. */
  name?: string
  className?: string
}) {
  const said = name ? `${label} ${name}` : iconOnly ? label : undefined
  const button = (
    <Button
      {...look}
      icon={iconOnly}
      className={className}
      disabled={blocked !== undefined || waits}
      aria-label={said}
      onClick={run}
    >
      {ActIcon ? <ActIcon aria-hidden="true" /> : null}
      {iconOnly ? null : label}
    </Button>
  )
  if (!gate.open || !blocked)
    return (
      <GateTip gate={gate} className={className}>
        {button}
      </GateTip>
    )
  return (
    <Tooltip content={blocked}>
      <span className={className ?? "inline-flex"} tabIndex={0}>
        {button}
        <span className="sr-only">{blocked}</span>
      </span>
    </Tooltip>
  )
}

export function ActItem({ act, className }: { act: Act; className?: string }) {
  const { label, icon, itemIcon: ActIcon = icon, gate, blocked, waits, run } = act
  return (
    <GatedMenuItem
      gate={gate}
      blocked={blocked}
      disabled={waits}
      className={className}
      onClick={run}
    >
      {ActIcon ? <ActIcon aria-hidden="true" /> : null}
      {label}
    </GatedMenuItem>
  )
}
