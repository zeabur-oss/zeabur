import type { ReactNode } from "react"

import { cn } from "@/lib/utils"
import { TabsList } from "@zeabur-oss/design-system/components/tabs"

/** The tabs of a page, underlined; a switch inside a page is a `TabsList`. */
export function PageTabsList({
  label,
  ruled = false,
  children,
}: {
  label?: string
  /** The line under the tabs, where they are not at the end of a bar that has one. */
  ruled?: boolean
  children: ReactNode
}) {
  return (
    <div className={cn("page-tabs", ruled && "border-b border-main")}>
      <TabsList aria-label={label} className="w-full">
        {children}
      </TabsList>
    </div>
  )
}
