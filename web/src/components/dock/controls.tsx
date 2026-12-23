import { createContext, use, type ReactNode } from "react"
import { createPortal } from "react-dom"

/** Where the shown tab's own controls go: the dock's one header row. */
export const ControlsSlot = createContext<HTMLElement | null>(null)

export function Controls({ shown, children }: { shown: boolean; children: ReactNode }) {
  const slot = use(ControlsSlot)
  return shown && slot ? createPortal(children, slot) : null
}
