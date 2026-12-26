import { useLayoutEffect, useRef, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The tabs of a page. When they do not fit they lose their icons (`data-compact`), and when they
 * still do not, a button scrolls on. */
export function TabRow({
  names,
  children,
}: {
  /** What the tabs say, to measure them again. */
  names: string
  children: ReactNode
}) {
  const t = useT()
  const ref = useRef<HTMLDivElement>(null)
  const [overflow, setOverflow] = useState<"none" | "more" | "end">("none")
  const list = () => ref.current?.querySelector<HTMLElement>("[role=tablist]") ?? undefined
  const showing = overflow !== "none"
  useLayoutEffect(() => {
    const row = list()
    if (!row) return
    const check = () => {
      const box = ref.current
      const wide = () => row.scrollWidth > row.clientWidth + 1
      box?.removeAttribute("data-compact")
      if (wide()) box?.setAttribute("data-compact", "")
      setOverflow(
        !wide() ? "none" : row.scrollLeft + row.clientWidth >= row.scrollWidth - 1 ? "end" : "more",
      )
    }
    check()
    row.addEventListener("scroll", check, { passive: true })
    const observer = new ResizeObserver(check)
    observer.observe(row)
    // Their widths change once the font is there.
    for (const tab of row.querySelectorAll("[role=tab]")) observer.observe(tab)
    return () => {
      row.removeEventListener("scroll", check)
      observer.disconnect()
    }
  }, [names])
  // The button narrows the row: keep the chosen tab clear of it.
  useLayoutEffect(() => {
    const row = list()
    const active = row?.querySelector<HTMLElement>("[aria-selected=true]")
    if (!row || !active || !showing) return
    const end = active.offsetLeft + active.offsetWidth - row.scrollLeft
    if (end > row.clientWidth) row.scrollLeft += end - row.clientWidth + 24
  }, [showing])
  return (
    <div ref={ref} className="group/tabs-row flex items-center gap-1">
      <div className="min-w-0 flex-1">{children}</div>
      {overflow === "none" ? null : (
        <Button
          variant="muted"
          size="icon-sm"
          aria-label={t("service.moreTabs")}
          className={cn(overflow === "end" && "invisible")}
          onClick={() => {
            const row = list()
            row?.scrollBy({
              left: row.clientWidth * 0.6,
              behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
            })
          }}
        >
          <CaretRightIcon aria-hidden="true" />
        </Button>
      )}
    </div>
  )
}
