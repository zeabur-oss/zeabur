import { useLocation } from "@tanstack/react-router"
import { useEffect, useRef, type ReactNode } from "react"

/** Links to the parts of a Settings page; each scrolls to its anchor and keeps it in the URL.
 * With `contents`, a plain list under a title that sticks beside the page from the lg width, and a
 * row that starts with `jump` below it. */
export function PartNav<Part extends string>({
  label,
  parts,
  name,
  mark,
  contents,
}: {
  label: string
  parts: readonly Part[]
  name: (part: Part) => string
  mark?: (part: Part) => ReactNode
  contents?: { title: string; jump: string }
}) {
  const links = parts.map((part) => (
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
  ))
  if (!contents)
    return (
      <nav aria-label={label} className="flex flex-wrap items-center gap-x-4 gap-y-1">
        {links}
      </nav>
    )
  return (
    <nav
      aria-label={label}
      className="flex flex-wrap items-baseline gap-x-4 gap-y-1 lg:sticky lg:top-8 lg:w-44 lg:shrink-0 lg:flex-col lg:items-stretch lg:gap-y-2"
    >
      <span className="type-meta font-medium text-main lg:hidden">{contents.jump}</span>
      <span className="hidden type-meta font-medium text-main lg:block">{contents.title}</span>
      {links}
    </nav>
  )
}

/** One part of a Settings page: the anchor its link scrolls to, also when the page opens on it. */
export function Part({
  id,
  label,
  description,
  children,
}: {
  id: string
  label: string
  description?: string
  children: ReactNode
}) {
  const hash = useLocation({ select: (l) => l.hash })
  const ref = useRef<HTMLElement>(null)
  // The parts mount after their data loads, later than the page's own effect runs.
  useEffect(() => {
    if (hash === id) ref.current?.scrollIntoView({ block: "start" })
  }, [hash, id])
  return (
    <section ref={ref} id={id} aria-label={label} className="scroll-mt-6">
      {description === undefined ? null : (
        <header className="mb-4 flex flex-col gap-1">
          <h2 className="type-name text-main">{label}</h2>
          <p className="type-meta text-secondary">{description}</p>
        </header>
      )}
      {children}
    </section>
  )
}
