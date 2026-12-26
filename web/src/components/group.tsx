import type { ComponentProps, ReactNode } from "react"

import { cn } from "@/lib/utils"
import { Container } from "@zeabur-oss/design-system/components/container"

/** Rows in one frame, with their title, count and action in its header. */
export function Group({
  id,
  title,
  count,
  description,
  wrap,
  action,
  children,
}: {
  id: string
  title: ReactNode
  count?: ReactNode
  description?: ReactNode
  /** A long summary or toolbar can take a second line. */
  wrap?: boolean
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <Container
      id={id}
      variant="list"
      className="min-w-0 scroll-mt-4"
      aria-labelledby={`${id}-title`}
      title={
        <>
          <h3 id={`${id}-title`} className={wrap ? "shrink-0" : "min-w-0 truncate"}>
            {title}
          </h3>
          {count === undefined ? null : (
            <span className={cn("font-normal text-secondary tabular-nums", !wrap && "shrink-0")}>
              {count}
            </span>
          )}
        </>
      }
      headerClassName={wrap ? "flex-wrap" : undefined}
      titleAction={action}
    >
      {description ? <p className="px-5 py-3 type-meta text-secondary">{description}</p> : null}
      {children}
    </Container>
  )
}

/** The one action in a group's header. */
export function GroupAction({ children, ...props }: ComponentProps<"button">) {
  return (
    <button
      type="button"
      className="flex items-center gap-1 rounded text-xs font-medium text-secondary transition-colors hover:text-main disabled:pointer-events-none disabled:opacity-50"
      {...props}
    >
      {children}
    </button>
  )
}

/** One row of a group: a name, what is known about it, and what a person can do. */
export function GroupRow({
  title,
  sub,
  mono,
  lead,
  children,
}: {
  title: ReactNode
  sub?: ReactNode
  mono?: boolean
  lead?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="flex min-h-14 min-w-0 items-center gap-3 px-4 py-2.5">
      {lead}
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span
          className={cn(
            "font-medium wrap-anywhere text-main",
            mono ? "type-mono font-medium" : "text-sm",
          )}
          translate={mono ? "no" : undefined}
        >
          {title}
        </span>
        {sub ? <span className="text-xs text-secondary">{sub}</span> : null}
      </div>
      {children}
    </div>
  )
}
