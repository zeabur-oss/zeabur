import { useState, type KeyboardEvent } from "react"

import type { Listed } from "@/api/file-pages"

/** How long the letters typed to find a name belong together. */
const TYPING = 800

/** What the keys do; each is absent where it does nothing. */
export interface Keys {
  rows: Listed[]
  /** The row the keyboard is at; -1 when none is. */
  index: number
  /** How many rows stand side by side. */
  across: number
  onIndex: (index: number, extend: boolean) => void
  onOpen?: () => void
  onPreview?: () => void
  onRename?: () => void
  onDelete?: () => void
  onCut?: () => void
  onCopy?: () => void
  onPaste?: () => void
  onUndo?: () => void
  onAll: () => void
  onEscape: () => void
  onUp?: () => void
  onBack?: () => void
  onForward?: () => void
}

const elsewhere = "input, textarea, [contenteditable=true], [role=dialog], [role=menu]"

const inside = (target: EventTarget, places: string) =>
  target instanceof Element && target.closest(places) !== null

function command(keys: Keys, event: KeyboardEvent): (() => void) | undefined {
  switch (event.key.toLowerCase()) {
    case "a":
      return keys.onAll
    case "c":
      return keys.onCopy
    case "x":
      return keys.onCut
    case "v":
      return keys.onPaste
    case "z":
      return event.shiftKey ? undefined : keys.onUndo
    case "arrowup":
      return event.metaKey ? keys.onUp : undefined
    case "backspace":
      return event.metaKey ? keys.onDelete : undefined
    default:
      return undefined
  }
}

const withAlt = (keys: Keys): Record<string, (() => void) | undefined> => ({
  ArrowUp: keys.onUp,
  ArrowLeft: keys.onBack,
  ArrowRight: keys.onForward,
})

const plain = (keys: Keys): Record<string, (() => void) | undefined> => ({
  Enter: keys.onOpen,
  " ": keys.onPreview,
  F2: keys.onRename,
  Delete: keys.onDelete,
  Escape: keys.onEscape,
})

function moved({ rows, index, across }: Keys, key: string): number | undefined {
  const steps: Record<string, number> = {
    ArrowDown: across,
    ArrowUp: -across,
    ...(across > 1 ? { ArrowRight: 1, ArrowLeft: -1 } : undefined),
  }
  if (rows.length === 0) return undefined
  if (key === "Home") return 0
  if (key === "End") return rows.length - 1
  const step = steps[key]
  if (step === undefined) return undefined
  if (index < 0) return 0
  return Math.max(0, Math.min(rows.length - 1, index + step))
}

/** The keys of a desktop's file manager. */
export function useKeys(keys: Keys) {
  const [typed] = useState(() => ({ text: "", at: 0 }))

  /** Goes to the first name that begins with the letters typed one after the other. */
  const search = (letter: string) => {
    const now = Date.now()
    typed.text = now - typed.at > TYPING ? letter : typed.text + letter
    typed.at = now
    const wanted = typed.text.toLowerCase()
    const found = keys.rows.findIndex((r) => r.name.toLowerCase().startsWith(wanted))
    if (found >= 0) keys.onIndex(found, false)
  }

  return (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || inside(event.target, elsewhere)) return
    const run = (action: (() => void) | undefined) => {
      if (!action) return
      event.preventDefault()
      event.stopPropagation()
      action()
    }
    if (event.metaKey || event.ctrlKey) return run(command(keys, event))
    if (event.altKey) return run(withAlt(keys)[event.key])
    // A button has these keys to itself.
    if (inside(event.target, "button, a")) return
    const next = moved(keys, event.key)
    if (next !== undefined) return run(() => keys.onIndex(next, event.shiftKey))
    const action = plain(keys)[event.key]
    if (action) return run(action)
    if (event.key.length === 1 && event.key !== " ") run(() => search(event.key))
  }
}
