import { useLocation } from "@tanstack/react-router"
import { useEffect, useRef, useState, type ReactNode } from "react"

import { cn } from "@/lib/utils"

/** Links to the parts of a Settings page; each scrolls to its anchor and keeps it in the URL. */
export function PartNav<Part extends string>({
  label,
  parts,
  name,
  mark,
}: {
  label: string
  parts: readonly Part[]
  name: (part: Part) => string
  mark?: (part: Part) => ReactNode
}) {
  return (
    <nav aria-label={label} className="flex flex-wrap items-center gap-x-4 gap-y-1">
      {parts.map((part) => (
        <a
          key={part}
          href={`#${part}`}
          onClick={(event) => {
            event.preventDefault()
            document.getElementById(part)?.scrollIntoView({ block: "start", behavior: "smooth" })
            history.replaceState(history.state, "", `#${part}`)
          }}
          className="flex items-center gap-1.5 type-meta text-secondary outline-none hover:text-main focus-visible:underline"
        >
          {name(part)}
          {mark?.(part)}
        </a>
      ))}
    </nav>
  )
}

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

/** One part of a Settings page: the anchor its link scrolls to, also when the page opens on it. */
export function Part({ id, label, children }: { id: string; label: string; children: ReactNode }) {
  const ref = useAnchor<HTMLElement>(id)
  return (
    <section ref={ref} id={id} aria-label={label} className="scroll-mt-6">
      {children}
    </section>
  )
}

/** Follows which part of a page is at the top of the scroll area, and which parts are there: some
 * arrive after the initial load, or never. */
export function watchParts<Part extends string>(
  container: HTMLElement,
  parts: readonly Part[],
  onChange: (present: Part[], current: Part | undefined) => void,
) {
  const main = container.closest("main")
  if (!main) return undefined
  const update = () => {
    const top = main.getBoundingClientRect().top
    const sections = parts.flatMap((id) => {
      const node = document.getElementById(id)
      return node ? [{ id, top: node.getBoundingClientRect().top - top }] : []
    })
    const atEnd = main.scrollTop > 0 && main.scrollTop + main.clientHeight >= main.scrollHeight - 1
    // Several short sections can share the last scroll position. Prefer the requested one.
    const current = atEnd
      ? (sections.find((s) => location.hash === `#${s.id}` && s.top >= -1) ?? sections.at(-1))
      : (sections.findLast((s) => s.top <= 32) ?? sections[0])
    onChange(
      sections.map((s) => s.id),
      current?.id,
    )
  }
  const observer = new ResizeObserver(update)
  observer.observe(main)
  observer.observe(container)
  main.addEventListener("scroll", update)
  window.addEventListener("hashchange", update)
  update()
  return () => {
    observer.disconnect()
    main.removeEventListener("scroll", update)
    window.removeEventListener("hashchange", update)
  }
}

const byHand = ["wheel", "touchmove", "keydown", "pointerdown"] as const

/** Scrolls to a section and stays there while the sections above it load, until the person
 * scrolls, types or clicks. */
function holdAt(id: string, container: HTMLElement) {
  const observer = new ResizeObserver(() =>
    document.getElementById(id)?.scrollIntoView({ block: "start" }),
  )
  observer.observe(container)
  const stop = () => {
    observer.disconnect()
    for (const event of byHand) window.removeEventListener(event, stop)
  }
  for (const event of byHand) window.addEventListener(event, stop, { passive: true })
  return stop
}

/** A long page of sections with their list at the left, which stays while the page scrolls and
 * marks the section being read. The sections carry the ids in `parts`. */
export function Contents<Part extends string>({
  label,
  parts,
  name,
  children,
}: {
  label: string
  parts: readonly Part[]
  name: (part: Part) => string
  children: ReactNode
}) {
  const body = useRef<HTMLDivElement>(null)
  const hash = useLocation({ select: (l) => l.hash })
  const [{ present, current }, setSeen] = useState<{ present: Part[]; current?: Part }>({
    present: [],
  })
  useEffect(() => {
    if (!body.current) return undefined
    return watchParts(body.current, parts, (next, at) =>
      setSeen((was) =>
        was.current === at && was.present.join() === next.join()
          ? was
          : { present: next, current: at },
      ),
    )
  }, [parts])
  const arrived = present.some((part) => part === hash)
  useEffect(() => {
    if (arrived && body.current) return holdAt(hash, body.current)
    return undefined
  }, [arrived, hash])
  return (
    <div className="@container">
      <div className="grid gap-x-10 gap-y-6 @3xl:grid-cols-side-nav">
        <nav aria-label={label} className="self-start @3xl:sticky @3xl:top-6">
          <ul className="flex flex-wrap gap-x-4 gap-y-1 @3xl:flex-col @3xl:gap-1">
            {present.map((part) => (
              <li key={part}>
                <a
                  href={`#${part}`}
                  aria-current={part === current ? "location" : undefined}
                  className={cn(
                    "flex items-center rounded-lg focus-inset type-body text-secondary hover:text-main @3xl:h-8 @3xl:px-3",
                    part === current && "@3xl:bg-v2-surface-hover @3xl:font-medium @3xl:text-main",
                  )}
                >
                  {name(part)}
                </a>
              </li>
            ))}
          </ul>
        </nav>
        <div ref={body} className="flex min-w-0 flex-col gap-10">
          {children}
        </div>
      </div>
    </div>
  )
}
