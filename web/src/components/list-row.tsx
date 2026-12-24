import type { ReactNode } from "react"

import { cn } from "@/lib/utils"
import { toneDot, type Tone } from "@zeabur-oss/design-system/variants/tone"

/** A row of a `Container variant="list"`: how it went, what it is, and what can be done with it. */
export function ListRow({
  tone,
  title,
  sub,
  children,
}: {
  tone: Tone
  title: ReactNode
  sub?: ReactNode
  /** Its buttons. */
  children?: ReactNode
}) {
  return (
    <li className="flex min-h-14 min-w-0 flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2.5">
      <span aria-hidden="true" className={cn("size-2 shrink-0 rounded-full", toneDot[tone])} />
      <div className="flex min-w-0 flex-1 basis-48 flex-col gap-0.5">
        <span className="type-body font-medium wrap-anywhere text-main">{title}</span>
        {sub ? <div className="type-meta wrap-anywhere text-secondary">{sub}</div> : null}
      </div>
      {children ? <div className="ml-auto flex shrink-0 items-center gap-1">{children}</div> : null}
    </li>
  )
}
