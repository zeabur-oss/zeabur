import { useEffect, useRef } from "react"

import { Kbd } from "@zeabur-oss/design-system/components/kbd"
import { SearchInput } from "@/components/search-input"
import { cn } from "@/lib/utils"

/** A filter above a long collection. With `slash`, `/` focuses it from anywhere on the page. */
export function FilterField({
  value,
  onChange,
  label,
  slash = false,
  wide = false,
  className,
  title,
  maxLength,
}: {
  value: string
  onChange: (value: string) => void
  label: string
  slash?: boolean
  /** Fills its row instead of keeping to a short field. */
  wide?: boolean
  className?: string
  title?: string
  maxLength?: number
}) {
  const ref = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (!slash) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return
      const target = event.target
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable || target.closest("input, textarea, select, [role=dialog]"))
      )
        return
      event.preventDefault()
      ref.current?.focus()
    }
    document.addEventListener("keydown", onKey)
    return () => document.removeEventListener("keydown", onKey)
  }, [slash])
  return (
    <label className={cn("relative block w-full", !wide && "sm:w-64", className)}>
      <SearchInput
        endSlot={slash && !value}
        ref={ref}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && value) {
            event.stopPropagation()
            onChange("")
          }
        }}
        aria-label={label}
        title={title}
        maxLength={maxLength}
        aria-keyshortcuts={slash ? "/" : undefined}
      />
      {slash && !value ? (
        <Kbd
          keys="/"
          aria-hidden="true"
          className="pointer-events-none absolute end-3 top-1/2 -translate-y-1/2 max-md:hidden"
        />
      ) : null}
    </label>
  )
}
