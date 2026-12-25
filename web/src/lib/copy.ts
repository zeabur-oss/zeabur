import { useState } from "react"

import { store } from "@/lib/stores"

/** A text to copy, and what follows once it is copied. */
export interface Copy {
  text: string
  onCopied?: () => void
}

/** Text the browser refused to copy, shown selected so that the person can copy it. */
export const refusedCopy = store<Copy | null>(null)

export async function copyText(text: string, onCopied?: () => void) {
  try {
    await navigator.clipboard.writeText(text)
    onCopied?.()
  } catch {
    refusedCopy.set({ text, onCopied })
  }
}

/** Copies text; `copied` stays true for 1.5 s after a copy works. */
export function useCopied() {
  const [copied, setCopied] = useState(false)
  const mark = () => {
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1500)
  }
  const copy = (text: string, onCopied?: () => void) =>
    copyText(text, () => {
      mark()
      onCopied?.()
    })
  return { copied, copy }
}
