import type { ComponentProps, ReactNode } from "react"

import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

export function LoadingRows({
  rows = 3,
  label,
  delay,
}: {
  rows?: number
  label: string
  delay?: ComponentProps<typeof Skeleton>["delay"]
}) {
  return (
    <output className="flex flex-col gap-2" aria-live="polite">
      <span className="sr-only">{label}</span>
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} delay={delay} className="h-10 w-full" />
      ))}
    </output>
  )
}

/** The page's column, for what shows before a page has its data: loading, an error, not found. */
export function Column({ children }: { children: ReactNode }) {
  return (
    <PageColumn width="content" className="my-6 md:my-8">
      {children}
    </PageColumn>
  )
}
