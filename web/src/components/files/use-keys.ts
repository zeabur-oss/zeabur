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
  onAll?: () => void
  onEscape: () => void
  onUp?: () => void
  onBack?: () => void
  onForward?: () => void
}

const elsewhere = "input, textarea, [contenteditable=true], [role=dialog], [role=menu]"

const inside = (target: EventTarget, places: string) =>
  target instanceof Element && target.closest(places) !== null

const withCommand = (keys: Keys): Record<string, (() => void) | undefined> => ({
  a: keys.onAll,
  c: keys.onCopy,
  x: keys.onCut,
  v: keys.onPaste,
  z: keys.onUndo,
})

/** The Mac's own keys. */
const withMeta = (keys: Keys): Record<string, (() => void) | undefined> => ({
  ArrowUp: keys.onUp,
  Backspace: keys.onDelete,
})

function command(keys: Keys, event: KeyboardEvent): (() => void) | undefined {
  if (event.shiftKey) return undefined
  const own = event.metaKey ? withMeta(keys)[event.key] : undefined
  return own ?? withCommand(keys)[event.key.toLowerCase()]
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

  const alone = ({ key, shiftKey }: KeyboardEvent): (() => void) | undefined => {
    const next = moved(keys, key)
    if (next !== undefined) return () => keys.onIndex(next, shiftKey)
    const letter = key.length === 1 && key !== " " && keys.rows.length > 0
    return plain(keys)[key] ?? (letter ? () => search(key) : undefined)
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
    if (!inside(event.target, "button, a")) run(alone(event))
  }
}
