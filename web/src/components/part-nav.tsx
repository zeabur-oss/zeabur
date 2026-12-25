import { useLocation } from "@tanstack/react-router"
import { useEffect, useRef } from "react"

/** Scrolls to the element when the URL names it. It can mount after its data or code loads, later
 * than the page's own effects run. */
export function useAnchor<E extends HTMLElement>(id: string) {
  const hash = useLocation({ select: (l) => l.hash })
  const ref = useRef<E>(null)
  useEffect(() => {
    if (hash === id) ref.current?.scrollIntoView({ block: "start" })
  }, [hash, id])
  return ref
}
