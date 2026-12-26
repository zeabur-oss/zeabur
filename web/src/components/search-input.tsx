import { Input } from "@zeabur-oss/design-system/components/input"
import type { ComponentProps } from "react"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import { cn } from "@/lib/utils"

/** A field to search or filter with. Its magnifying glass says so without a placeholder. */
export function SearchInput({ className, ...props }: ComponentProps<typeof Input>) {
  return (
    <span className={cn("relative block w-full min-w-0", className)}>
      <MagnifyingGlassIcon
        aria-hidden="true"
        className="pointer-events-none absolute start-3 top-1/2 size-4 -translate-y-1/2 text-secondary"
      />
      <Input startSlot type="search" {...props} />
    </span>
  )
}
