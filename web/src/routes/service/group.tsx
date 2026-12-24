import type { ReactNode } from "react"

import { Container } from "@zeabur-oss/design-system/components/container"

/** Rows in one frame, with their title, count and action in its header. */
export function Group({
  id,
  title,
  count,
  action,
  children,
}: {
  id: string
  title: ReactNode
  count?: ReactNode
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
          <h3 id={`${id}-title`} className="min-w-0 truncate">
            {title}
          </h3>
          {count === undefined ? null : (
            <span className="shrink-0 font-normal text-tertiary tabular-nums">{count}</span>
          )}
        </>
      }
      titleAction={action}
    >
      {children}
    </Container>
  )
}
